//! Shared transcript text layout, hit testing and selection for the Win32 canvas.

use super::{
    markdown::{spans_plain_text, Block},
    paint::line_height,
    theme::Rgb,
    transcript_model::MessageCard,
    widgets::sys_rgb,
};
use std::{borrow::Cow, ops::Range, ptr::null, rc::Rc};
use unicode_segmentation::UnicodeSegmentation;
use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::*};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct BlockKey(pub usize, pub usize);

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Position(pub BlockKey, pub usize);

impl Position {
    fn card(self) -> usize {
        let Self(BlockKey(card, _), _) = self;
        card
    }
}

pub(super) struct TextHit {
    pub area: RECT,
    pub key: BlockKey,
    pub text: Rc<TextLayout>,
}

pub(super) fn position_at(hits: &[TextHit], x: i32, y: i32, nearest: bool) -> Option<Position> {
    if !nearest {
        return hits.iter().find_map(|hit| {
            hit.text
                .hit(hit.area, x, y, false)
                .map(|byte| Position(hit.key, byte))
        });
    }
    let hit = hits
        .iter()
        .min_by_key(|hit| (hit.area.top - y).max(y - hit.area.bottom + 1).max(0))?;
    let x = if y < hit.area.top {
        hit.area.left
    } else if y >= hit.area.bottom {
        hit.area.right
    } else {
        x
    };
    hit.text
        .hit(hit.area, x, y, true)
        .map(|byte| Position(hit.key, byte))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Selection(pub Position, pub Position);

impl Selection {
    fn ordered(self) -> (Position, Position) {
        (self.0.min(self.1), self.0.max(self.1))
    }

    fn in_block(self, key: BlockKey, len: usize) -> Option<Range<usize>> {
        let (start, end) = self.ordered();
        if key < start.0 || key > end.0 || start == end {
            return None;
        }
        Some((if key == start.0 { start.1 } else { 0 })..(if key == end.0 { end.1 } else { len }))
    }

    pub fn text(self, cards: &[MessageCard]) -> Option<String> {
        let (start, end) = self.ordered();
        let mut result = String::new();
        let mut previous_card = None;
        let span = cards.get(start.card()..=end.card())?;
        for (index, card) in span.iter().enumerate() {
            let card_index = start.card() + index;
            for (block_index, block) in card.blocks.iter().enumerate() {
                let Some(text) = block_text(block) else {
                    continue;
                };
                let Some(range) = self.in_block(BlockKey(card_index, block_index), text.len())
                else {
                    continue;
                };
                let part = text.get(range)?;
                if part.is_empty() {
                    continue;
                }
                if let Some(previous) = previous_card {
                    result.push_str(if previous == card_index { "\n" } else { "\n\n" });
                }
                result.push_str(part);
                previous_card = Some(card_index);
            }
        }
        (!result.is_empty()).then_some(result)
    }

    pub fn survives(self, old: &[MessageCard], new: &[MessageCard]) -> bool {
        [self.0, self.1]
            .into_iter()
            .all(|Position(BlockKey(card, block), byte)| {
                let prefix = |cards: &[MessageCard]| {
                    let text = block_text(cards.get(card)?.blocks.get(block)?)?;
                    if byte == text.len() || text.grapheme_indices(true).any(|(i, _)| i == byte) {
                        text.get(..byte).map(str::to_owned)
                    } else {
                        None
                    }
                };
                old.get(card)
                    .zip(new.get(card))
                    .is_some_and(|(a, b)| a.id == b.id)
                    && prefix(old).is_some_and(|old| prefix(new).as_ref() == Some(&old))
            })
            && self.text(old) == self.text(new)
    }

    pub fn all(cards: &[MessageCard]) -> Option<Self> {
        let mut blocks = cards.iter().enumerate().flat_map(|(card, item)| {
            item.blocks
                .iter()
                .enumerate()
                .filter_map(move |(block, value)| {
                    let len = block_text(value)?.len();
                    (len > 0).then_some((BlockKey(card, block), len))
                })
        });
        let first = blocks.next()?;
        let (last, len) = blocks.next_back().unwrap_or(first);
        Some(Self(Position(first.0, 0), Position(last, len)))
    }
}

pub(super) fn block_text(block: &Block) -> Option<Cow<'_, str>> {
    match block {
        Block::Heading { text, .. } | Block::CodeBlock { code: text, .. } => Some(text.into()),
        Block::Paragraph(spans) | Block::Quote(spans) | Block::ListItem { spans, .. } => {
            Some(spans_plain_text(spans).into())
        }
        Block::Divider => None,
    }
}

#[derive(Debug)]
struct Line {
    wide: Vec<u16>,
    // UTF-8 source boundary and cumulative pixel advance, including the end boundary.
    stops: Vec<(usize, i32)>,
}

impl Line {
    fn width(&self) -> i32 {
        self.stops.last().unwrap().1
    }

    fn hit(&self, x: i32) -> usize {
        let index = self.stops.partition_point(|&(_, advance)| advance < x);
        match (index.checked_sub(1), self.stops.get(index)) {
            (Some(before), Some(&(end, right))) => {
                let (start, left) = self.stops[before];
                if x - left < right - x {
                    start
                } else {
                    end
                }
            }
            (_, Some(&(start, _))) => start,
            _ => self.stops.last().unwrap().0,
        }
    }

    fn selected_pixels(&self, range: &Range<usize>) -> Option<(i32, i32)> {
        let at = |byte| {
            let i = self.stops.partition_point(|&(offset, _)| offset < byte);
            self.stops[i.min(self.stops.len() - 1)].1
        };
        let (left, right) = (at(range.start), at(range.end));
        (left < right).then_some((left, right))
    }
}

pub(super) struct TextLayout {
    line_height: i32,
    len: usize,
    lines: Vec<Line>,
}

impl TextLayout {
    pub unsafe fn new(dc: HDC, font: HFONT, text: &str, width: i32) -> Self {
        let height = line_height(dc, font);
        let old_font = SelectObject(dc, font as _);
        let layout = Self::wrap(text, width.max(1), height, |wide| {
            let mut advances = vec![0; wide.len()];
            if !wide.is_empty() {
                let mut size = Default::default();
                GetTextExtentExPointW(
                    dc,
                    wide.as_ptr(),
                    wide.len() as i32,
                    i32::MAX,
                    std::ptr::null_mut(),
                    advances.as_mut_ptr(),
                    &mut size,
                );
            }
            advances
        });
        SelectObject(dc, old_font);
        layout
    }

    fn wrap(
        text: &str,
        width: i32,
        line_height: i32,
        measure: impl Fn(&[u16]) -> Vec<i32>,
    ) -> Self {
        let mut lines = Vec::new();
        let mut offset = 0;
        for raw in text.split('\n') {
            let mut wide = Vec::new();
            // Each stop records source bytes, UTF-16 units and a preferred word-break boundary.
            let mut stops = vec![(offset, 0, false)];
            for (byte, cluster) in raw.grapheme_indices(true) {
                wide.extend(if cluster == "\t" { "    " } else { cluster }.encode_utf16());
                stops.push((
                    offset + byte + cluster.len(),
                    wide.len(),
                    word_break(cluster),
                ));
            }
            let advances = measure(&wide);
            let advance = |i: usize| stops[i].1.checked_sub(1).map_or(0, |j| advances[j]);
            let mut first = 0;
            loop {
                let base = advance(first);
                let mut last = first;
                let mut preferred = None;
                while last + 1 < stops.len() {
                    if last > first && advance(last + 1) - base > width {
                        break;
                    }
                    last += 1;
                    if stops[last].2 {
                        preferred = Some(last);
                    }
                }
                if last + 1 < stops.len() {
                    last = preferred.unwrap_or(last);
                }
                let origin = stops[first].1;
                let line = &wide[origin..stops[last].1];
                // Measure wrapped runs independently so line-edge kerning matches painting.
                let line_advances = if first == 0 && last + 1 == stops.len() {
                    &advances
                } else {
                    &measure(line)
                };
                let mut x = 0;
                lines.push(Line {
                    wide: line.to_vec(),
                    stops: (first..=last)
                        .map(|i| {
                            if let Some(unit) = (stops[i].1 - origin).checked_sub(1) {
                                x = x.max(line_advances[unit]);
                            }
                            (stops[i].0, x)
                        })
                        .collect(),
                });
                if last + 1 == stops.len() {
                    break;
                }
                first = last;
            }
            offset += raw.len() + 1;
        }
        Self {
            line_height,
            len: text.len(),
            lines,
        }
    }

    pub fn height(&self) -> i32 {
        self.lines.len() as i32 * self.line_height
    }

    pub fn hit(&self, area: RECT, x: i32, y: i32, nearest: bool) -> Option<usize> {
        let row = ((y - area.top).div_euclid(self.line_height))
            .clamp(0, self.lines.len() as i32 - 1) as usize;
        let line = &self.lines[row];
        let x = x - area.left;
        if !nearest
            && (y < area.top
                || y >= area.bottom
                || x < 0
                || x >= line.width().min(area.right - area.left))
        {
            return None;
        }
        Some(line.hit(x))
    }

    pub unsafe fn paint(
        &self,
        dc: HDC,
        area: RECT,
        font: HFONT,
        fg: Rgb,
        rows: Range<i32>,
        selection: Option<Range<usize>>,
    ) {
        let old_font = SelectObject(dc, font as _);
        let old_mode = SetBkMode(dc, TRANSPARENT as i32);
        let old_fg = SetTextColor(dc, fg.colorref());
        let old_bg = SetBkColor(dc, sys_rgb(COLOR_HIGHLIGHT).colorref());
        let first = ((rows.start - area.top).div_euclid(self.line_height))
            .clamp(0, self.lines.len() as i32) as usize;
        let last = ((rows.end - area.top - 1).div_euclid(self.line_height) + 1)
            .clamp(first as i32, self.lines.len() as i32) as usize;
        for (i, line) in self.lines.iter().enumerate().take(last).skip(first) {
            let y = area.top + self.line_height * i as i32;
            ExtTextOutW(
                dc,
                area.left,
                y,
                ETO_CLIPPED,
                &area,
                line.wide.as_ptr(),
                line.wide.len() as u32,
                null(),
            );
            if let Some((left, right)) = selection
                .as_ref()
                .and_then(|range| line.selected_pixels(range))
            {
                let clip = RECT {
                    left: (area.left + left).min(area.right),
                    top: y,
                    right: (area.left + right).min(area.right),
                    bottom: y + self.line_height,
                };
                SetTextColor(dc, sys_rgb(COLOR_HIGHLIGHTTEXT).colorref());
                ExtTextOutW(
                    dc,
                    area.left,
                    y,
                    ETO_CLIPPED | ETO_OPAQUE,
                    &clip,
                    line.wide.as_ptr(),
                    line.wide.len() as u32,
                    null(),
                );
                SetTextColor(dc, fg.colorref());
            }
        }
        SetBkColor(dc, old_bg);
        SetTextColor(dc, old_fg);
        SetBkMode(dc, old_mode);
        SelectObject(dc, old_font);
    }

    pub fn selected(&self, key: BlockKey, selection: Option<Selection>) -> Option<Range<usize>> {
        selection.and_then(|s| s.in_block(key, self.len))
    }
}

fn word_break(cluster: &str) -> bool {
    cluster.chars().next().is_some_and(|ch| {
        ch.is_whitespace() || matches!(ch, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{ac00}'..='\u{d7af}' | '\u{20000}'..='\u{323af}')
    })
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::ui::{
        markdown,
        transcript_model::{MessageKind, MessageRole},
    };

    pub(in crate::ui) fn card(id: &str, body: &str) -> MessageCard {
        MessageCard {
            id: id.into(),
            role: MessageRole::Assistant,
            role_label: "Assistant".into(),
            kind: MessageKind::History,
            raw_text: body.into(),
            blocks: markdown::parse(body),
            attachments: vec![],
        }
    }

    #[test]
    fn chat_text_selection_keeps_display_text_and_document_order() {
        let cards = [
            card("a", "# 标题\n\n**正文** 与 `代码`"),
            card("b", "```text\na\tb\nc\n```"),
        ];
        let start = Position(BlockKey(0, 1), "正".len());
        let end = Position(BlockKey(1, 0), 3);
        assert_eq!(
            Selection(end, start).text(&cards).as_deref(),
            Some("文 与 `代码`\n\na\tb")
        );
        assert_eq!(Selection(start, start).text(&cards), None);
        assert_eq!(
            Selection::all(&cards).unwrap().text(&cards).as_deref(),
            Some("标题\n正文 与 `代码`\n\na\tb\nc")
        );
    }

    #[test]
    fn chat_text_wrapping_does_not_split_graphemes_or_insert_copied_newlines() {
        let input = "中👩‍💻e\u{301}\nA";
        let layout = TextLayout::wrap(input, 3, 10, |wide| (1..=wide.len() as i32).collect());
        let boundary = "中👩‍💻".len();
        assert_eq!(layout.height(), 40);
        assert_eq!(layout.lines[1].hit(2), "中".len());
        assert_eq!(layout.lines[1].hit(3), boundary);
        assert_eq!(
            layout.lines[1].selected_pixels(&("中".len()..boundary)),
            Some((0, 5))
        );
        assert_eq!(layout.lines[2].hit(2), "中👩‍💻e\u{301}".len());
        let cards = [card("a", input)];
        assert_eq!(
            Selection::all(&cards).unwrap().text(&cards).as_deref(),
            Some(input)
        );
    }

    #[test]
    fn chat_text_selection_survives_streaming_append_but_not_replacement() {
        let old = [card("a", "中e")];
        let selection = Selection::all(&old).unwrap();
        assert!(selection.survives(&old, &[card("a", "中e then more")]));
        assert!(!selection.survives(&old, &[card("a", "中e\u{301}")]));
        assert!(!selection.survives(&old, &[card("b", "中e")]));
        assert!(!selection.survives(&old, &[card("a", "文e")]));
    }
}
