//! Lossless lightweight Markdown block and inline parser for custom-drawn chat rendering.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineSpan {
    Plain(String),
    Bold(String),
    Code(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Block {
    Heading {
        level: u8,
        text: String,
    },
    Paragraph(Vec<InlineSpan>),
    CodeBlock {
        language: String,
        code: String,
    },
    ListItem {
        marker: String,
        spans: Vec<InlineSpan>,
    },
    Quote(Vec<InlineSpan>),
    Divider,
}

pub fn visible_text(text: &str) -> String {
    text.replace('\0', "\\0")
}

/// Parse Markdown into structured render blocks without silently truncating text.
pub fn parse(raw: &str) -> Vec<Block> {
    let normalized = visible_text(raw).replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized.split('\n').collect();
    let mut blocks = Vec::new();
    let mut paragraph = Vec::<String>::new();
    let mut index = 0;

    let flush_paragraph = |paragraph: &mut Vec<String>, blocks: &mut Vec<Block>| {
        if !paragraph.is_empty() {
            let joined = paragraph.join("\n");
            blocks.push(Block::Paragraph(parse_inline(&joined)));
            paragraph.clear();
        }
    };

    while index < lines.len() {
        let line = lines[index];
        let trimmed = line.trim();

        if let Some(fence_rest) = trimmed.strip_prefix("```") {
            flush_paragraph(&mut paragraph, &mut blocks);
            let language = fence_rest.trim().to_owned();
            let mut code_lines = Vec::new();
            index += 1;
            while index < lines.len() {
                if lines[index].trim().starts_with("```") {
                    index += 1;
                    break;
                }
                code_lines.push(lines[index]);
                index += 1;
            }
            blocks.push(Block::CodeBlock {
                language,
                code: code_lines.join("\n"),
            });
            continue;
        }

        if trimmed.is_empty() {
            flush_paragraph(&mut paragraph, &mut blocks);
            index += 1;
            continue;
        }

        if is_divider(trimmed) {
            flush_paragraph(&mut paragraph, &mut blocks);
            blocks.push(Block::Divider);
            index += 1;
            continue;
        }

        if let Some((level, heading)) = parse_heading(trimmed) {
            flush_paragraph(&mut paragraph, &mut blocks);
            blocks.push(Block::Heading {
                level,
                text: heading.to_owned(),
            });
            index += 1;
            continue;
        }

        if let Some(quote) = trimmed.strip_prefix('>') {
            flush_paragraph(&mut paragraph, &mut blocks);
            let mut quote_lines = vec![quote.trim_start().to_owned()];
            index += 1;
            while index < lines.len() {
                if let Some(next_quote) = lines[index].trim().strip_prefix('>') {
                    quote_lines.push(next_quote.trim_start().to_owned());
                    index += 1;
                } else {
                    break;
                }
            }
            blocks.push(Block::Quote(parse_inline(&quote_lines.join("\n"))));
            continue;
        }

        if let Some((marker, body)) = parse_list_item(line) {
            flush_paragraph(&mut paragraph, &mut blocks);
            blocks.push(Block::ListItem {
                marker,
                spans: parse_inline(body),
            });
            index += 1;
            continue;
        }

        paragraph.push(line.to_owned());
        index += 1;
    }

    flush_paragraph(&mut paragraph, &mut blocks);
    blocks
}

fn is_divider(trimmed: &str) -> bool {
    if trimmed.len() < 3 {
        return false;
    }
    let first = trimmed.chars().next().unwrap_or(' ');
    matches!(first, '-' | '*' | '_') && trimmed.chars().all(|ch| ch == first || ch == ' ')
}

fn parse_heading(trimmed: &str) -> Option<(u8, &str)> {
    let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
    if (1..=4).contains(&hashes) {
        let rest = &trimmed[hashes..];
        if let Some(text) = rest.strip_prefix(' ') {
            let text = text.trim();
            if !text.is_empty() {
                return Some((hashes as u8, text));
            }
        }
    }
    None
}

fn parse_list_item(line: &str) -> Option<(String, &str)> {
    let trimmed = line.trim_start();
    for prefix in ["- ", "* ", "+ ", "• "] {
        if let Some(rest) = trimmed.strip_prefix(prefix) {
            return Some(("•".into(), rest));
        }
    }
    let digits = trimmed.bytes().take_while(|b| b.is_ascii_digit()).count();
    if digits > 0 && digits <= 4 {
        let after = &trimmed[digits..];
        if let Some(rest) = after
            .strip_prefix(". ")
            .or_else(|| after.strip_prefix(") "))
        {
            return Some((format!("{}.", &trimmed[..digits]), rest));
        }
    }
    None
}

/// Parse inline `` `code` `` and `**bold**` spans while keeping unmatched delimiters intact.
pub fn parse_inline(text: &str) -> Vec<InlineSpan> {
    let mut spans = Vec::new();
    let mut plain = String::new();
    let bytes = text.as_bytes();
    let mut i = 0;

    let flush_plain = |plain: &mut String, spans: &mut Vec<InlineSpan>| {
        if !plain.is_empty() {
            spans.push(InlineSpan::Plain(std::mem::take(plain)));
        }
    };

    while i < bytes.len() {
        if bytes[i] == b'`' {
            if let Some(rel_end) = text[i + 1..].find('`') {
                let code = &text[i + 1..i + 1 + rel_end];
                if !code.is_empty() && !code.contains('\n') {
                    flush_plain(&mut plain, &mut spans);
                    spans.push(InlineSpan::Code(code.to_owned()));
                    i += rel_end + 2;
                    continue;
                }
            }
        }
        if bytes[i] == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            if let Some(rel_end) = text[i + 2..].find("**") {
                let bold = &text[i + 2..i + 2 + rel_end];
                if !bold.is_empty() && !bold.contains('\n') {
                    flush_plain(&mut plain, &mut spans);
                    spans.push(InlineSpan::Bold(bold.to_owned()));
                    i += rel_end + 4;
                    continue;
                }
            }
        }
        let ch = text[i..].chars().next().unwrap();
        plain.push(ch);
        i += ch.len_utf8();
    }

    flush_plain(&mut plain, &mut spans);
    spans
}

pub fn spans_plain_text(spans: &[InlineSpan]) -> String {
    let mut out = String::new();
    for span in spans {
        match span {
            InlineSpan::Plain(s) | InlineSpan::Bold(s) => out.push_str(s),
            InlineSpan::Code(s) => {
                out.push('`');
                out.push_str(s);
                out.push('`');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_headings_code_blocks_lists_quotes_and_dividers() {
        let src = "# 标题\n\n普通段落含 **加粗** 和 `cargo test`。\n\n- 第一项\n2. 第二项\n\n> 引用内容\n\n---\n\n```rust\nfn main() {}\n```";
        let blocks = parse(src);
        assert_eq!(
            blocks,
            vec![
                Block::Heading {
                    level: 1,
                    text: "标题".into(),
                },
                Block::Paragraph(vec![
                    InlineSpan::Plain("普通段落含 ".into()),
                    InlineSpan::Bold("加粗".into()),
                    InlineSpan::Plain(" 和 ".into()),
                    InlineSpan::Code("cargo test".into()),
                    InlineSpan::Plain("。".into()),
                ]),
                Block::ListItem {
                    marker: "•".into(),
                    spans: vec![InlineSpan::Plain("第一项".into())],
                },
                Block::ListItem {
                    marker: "2.".into(),
                    spans: vec![InlineSpan::Plain("第二项".into())],
                },
                Block::Quote(vec![InlineSpan::Plain("引用内容".into())]),
                Block::Divider,
                Block::CodeBlock {
                    language: "rust".into(),
                    code: "fn main() {}".into(),
                },
            ]
        );
    }

    #[test]
    fn handles_unclosed_streaming_code_fence_and_nul_losslessly() {
        let blocks = parse("```python\nprint('中文\0后续')");
        assert_eq!(
            blocks,
            vec![Block::CodeBlock {
                language: "python".into(),
                code: "print('中文\\0后续')".into(),
            }]
        );
    }

    #[test]
    fn preserves_unmatched_inline_delimiters() {
        assert_eq!(
            parse_inline("未闭合 `code 和 **bold"),
            vec![InlineSpan::Plain("未闭合 `code 和 **bold".into())]
        );
    }
}
