//! Rendering routines for the custom-drawn ChatView canvas: welcome hero, bubbles, Markdown & scrollbar.

use super::{
    chat_text::{block_text, BlockKey, TextHit, TextLayout},
    chat_view::{ChatState, HitAction, HitTarget},
    layout::{scale, NEW, SEARCH, SETTINGS},
    markdown::{Block, InlineSpan},
    paint::{measure_text, Canvas, FontSet, Icon},
    transcript_model::{MessageCard, MessageKind, MessageRole},
    widgets::sys_rgb,
};
use std::rc::Rc;
use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::*};

pub(super) unsafe fn paint_welcome(
    canvas: &Canvas,
    dc: HDC,
    state: &mut ChatState,
    w: i32,
    h: i32,
) {
    let dpi = state.dpi;
    let p = state.palette;
    let card_w = (w - scale(48, dpi)).clamp(scale(320, dpi), scale(560, dpi));
    let card_h = scale(340, dpi).min(h - scale(24, dpi)).max(scale(260, dpi));
    let left = (w - card_w) / 2;
    let top = ((h - card_h) / 2).max(scale(14, dpi));
    let card = RECT {
        left,
        top,
        right: left + card_w,
        bottom: top + card_h,
    };

    let surface = if state.high_contrast {
        sys_rgb(COLOR_WINDOW)
    } else {
        p.surface
    };
    let border = if state.high_contrast {
        sys_rgb(COLOR_WINDOWTEXT)
    } else {
        p.border
    };
    let fg = if state.high_contrast {
        sys_rgb(COLOR_WINDOWTEXT)
    } else {
        p.text
    };
    let dim = if state.high_contrast {
        sys_rgb(COLOR_WINDOWTEXT)
    } else {
        p.text_dim
    };

    canvas.card(card, scale(16, dpi), surface, border);

    let pad = scale(26, dpi);
    let mut y = top + scale(24, dpi);
    canvas.draw_icon(
        Icon::Brand,
        left + pad + scale(14, dpi),
        y + scale(14, dpi),
        scale(28, dpi),
        p.accent,
    );
    canvas.draw_text(
        "欢迎使用 miniQ",
        RECT {
            left: left + pad + scale(38, dpi),
            top: y - scale(2, dpi),
            right: card.right - pad,
            bottom: y + scale(32, dpi),
        },
        state.fonts.brand,
        fg,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE,
    );
    y += scale(38, dpi);
    canvas.draw_text(
        "你的本地智能助手 · 轻量自绘极速界面，适配 Windows 7 SP1",
        RECT {
            left: left + pad,
            top: y,
            right: card.right - pad,
            bottom: y + scale(22, dpi),
        },
        state.fonts.small,
        dim,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );
    y += scale(32, dpi);

    let steps = [
        (
            "1",
            "配置模型服务",
            "连接在线 API 或本地模型（本地服务可不填密钥）",
        ),
        (
            "2",
            "新建或选择会话",
            "为项目目录创建独立会话，支持历史检索与技能复用",
        ),
        (
            "3",
            "对话与附件粘贴",
            "支持 Markdown 代码高亮卡片、粘贴图片/文件，Ctrl+Enter 快捷发送",
        ),
    ];
    let step_h = scale(48, dpi);
    for (num, title, desc) in steps {
        let strip = RECT {
            left: left + pad,
            top: y,
            right: card.right - pad,
            bottom: y + step_h,
        };
        if !state.high_contrast {
            canvas.fill_round_rect(strip, scale(10, dpi), p.surface_subtle);
        }
        canvas.fill_circle(
            strip.left + scale(20, dpi),
            strip.top + step_h / 2,
            scale(11, dpi),
            p.accent_soft,
        );
        canvas.draw_text(
            num,
            RECT {
                left: strip.left + scale(8, dpi),
                top: strip.top,
                right: strip.left + scale(32, dpi),
                bottom: strip.bottom,
            },
            state.fonts.small_bold,
            p.accent,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
        canvas.draw_text(
            title,
            RECT {
                left: strip.left + scale(42, dpi),
                top: strip.top + scale(6, dpi),
                right: strip.right - scale(12, dpi),
                bottom: strip.top + scale(24, dpi),
            },
            state.fonts.body_bold,
            fg,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        canvas.draw_text(
            desc,
            RECT {
                left: strip.left + scale(42, dpi),
                top: strip.top + scale(24, dpi),
                right: strip.right - scale(12, dpi),
                bottom: strip.bottom - scale(4, dpi),
            },
            state.fonts.small,
            dim,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        y += step_h + scale(10, dpi);
    }

    y += scale(6, dpi);
    let btn_h = scale(34, dpi);
    let gap = scale(10, dpi);
    let mut bx = left + pad;
    for (label, cmd, primary) in [
        ("配置模型", SETTINGS, true),
        ("新建会话", NEW, false),
        ("搜索会话", SEARCH, false),
    ] {
        let (tw, _) = measure_text(dc, label, 200, state.fonts.small_bold, DT_SINGLELINE);
        let bw = tw + scale(28, dpi);
        if bx + bw > card.right - pad {
            break;
        }
        let rect = RECT {
            left: bx,
            top: y,
            right: bx + bw,
            bottom: y + btn_h,
        };
        let hovered = state.hover_index == Some(state.hits.len());
        let (bg, text_c, bd) = if primary {
            (
                if hovered { p.accent_hover } else { p.accent },
                p.accent_fg,
                None,
            )
        } else {
            (
                if hovered { p.hover } else { p.surface },
                fg,
                Some(if hovered { p.border_strong } else { p.border }),
            )
        };
        canvas.fill_round_rect(rect, scale(8, dpi), bg);
        if let Some(border_c) = bd {
            canvas.stroke_round_rect(rect, scale(8, dpi), 1.0, border_c);
        }
        canvas.draw_text(
            label,
            rect,
            state.fonts.small_bold,
            text_c,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
        state.hits.push(HitTarget {
            rect,
            action: HitAction::TriggerCommand(cmd),
        });
        bx += bw + gap;
    }
}

pub(super) unsafe fn paint_messages(
    canvas: &Canvas,
    dc: HDC,
    state: &mut ChatState,
    w: i32,
    h: i32,
) {
    let dpi = state.dpi;
    let usable_w = (w - scale(16, dpi)).max(scale(260, dpi));
    let pad_x = scale(20, dpi);
    let col_w = (usable_w - pad_x * 2)
        .min(scale(860, dpi))
        .max(scale(220, dpi));
    let col_left = ((usable_w - col_w) / 2).max(pad_x);

    let card_gap = scale(14, dpi);
    let top_pad = scale(16, dpi);
    let bottom_pad = scale(20, dpi);
    let mut layouts = std::mem::take(&mut state.text_layouts);
    if layouts.width != col_w {
        layouts.cards.clear();
        layouts.width = col_w;
    }
    let mut total_h = top_pad;
    for (index, card) in state.cards.iter().enumerate() {
        if index == layouts.cards.len() {
            let width = card_max_width(card.role, col_w);
            let inner_w = (width - scale(16, dpi) * 2).max(40);
            let blocks: Vec<_> = card
                .blocks
                .iter()
                .map(|block| BlockLayout::new(dc, block, inner_w, &state.fonts, dpi))
                .collect();
            layouts
                .cards
                .push((card_height(card, &blocks, dpi), blocks));
        }
        total_h += layouts.cards[index].0 + card_gap;
    }
    state.content_height = (total_h - card_gap + bottom_pad).max(h);
    state.clamp_scroll();

    let mut y = top_pad - state.scroll_y;
    for (idx, (ch, blocks)) in layouts.cards.iter().enumerate() {
        let next_y = y + *ch + card_gap;
        if next_y < -scale(40, dpi) || y > h + scale(40, dpi) {
            y = next_y;
            continue;
        }
        let card = state.cards[idx].clone();
        let max_card_w = card_max_width(card.role, col_w);
        let left = if card.role == MessageRole::User {
            col_left + col_w - max_card_w
        } else {
            col_left
        };
        let rect = RECT {
            left,
            top: y,
            right: left + max_card_w,
            bottom: y + *ch,
        };
        paint_card(canvas, dc, state, idx, &card, blocks, rect);
        y = next_y;
    }

    state.text_layouts = layouts;
    paint_scrollbar(canvas, state, w, h);
}

#[derive(Default)]
pub(super) struct TranscriptLayouts {
    width: i32,
    cards: Vec<(i32, Vec<BlockLayout>)>,
}

impl TranscriptLayouts {
    pub fn retain_unchanged_prefix(&mut self, old: &[MessageCard], new: &[MessageCard]) {
        let unchanged = old
            .iter()
            .zip(new)
            .take_while(|(a, b)| {
                a.role == b.role
                    && a.blocks == b.blocks
                    && a.attachments.len() == b.attachments.len()
            })
            .count();
        self.cards.truncate(unchanged);
    }
}

fn card_max_width(role: MessageRole, col_w: i32) -> i32 {
    if role == MessageRole::User {
        (col_w * 78) / 100
    } else {
        (col_w * 94) / 100
    }
}

fn card_height(card: &MessageCard, blocks: &[BlockLayout], dpi: i32) -> i32 {
    let mut h = scale(12, dpi) + scale(30, dpi);
    let block_gap = scale(8, dpi);
    for (i, block) in blocks.iter().enumerate() {
        h += block.height;
        if i + 1 < blocks.len() {
            h += block_gap;
        }
    }
    if !card.attachments.is_empty() {
        if !card.blocks.is_empty() {
            h += block_gap + scale(2, dpi);
        }
        h += card.attachments.len() as i32 * (scale(28, dpi) + scale(6, dpi)) - scale(6, dpi);
    }
    h + scale(12, dpi)
}

struct BlockLayout {
    text: Option<Rc<TextLayout>>,
    font: HFONT,
    left: i32,
    right: i32,
    top: i32,
    height: i32,
}

impl BlockLayout {
    unsafe fn new(dc: HDC, block: &Block, width: i32, fonts: &FontSet, dpi: i32) -> Self {
        let pad = scale(10, dpi);
        let (font, left, right, top, bottom) = match block {
            Block::Heading { level, .. } => (
                if *level <= 2 {
                    fonts.heading
                } else {
                    fonts.subheading
                },
                0,
                0,
                0,
                scale(2, dpi),
            ),
            Block::Paragraph(spans) if spans.iter().all(|s| matches!(s, InlineSpan::Bold(_))) => {
                (fonts.body_bold, 0, 0, 0, 0)
            }
            Block::ListItem { .. } => (fonts.body, scale(18, dpi), 0, 0, 0),
            Block::Quote(_) => (
                fonts.body,
                scale(14, dpi),
                pad,
                scale(6, dpi),
                scale(6, dpi),
            ),
            Block::CodeBlock { .. } => (fonts.mono, pad, pad, scale(28, dpi) + pad, pad),
            Block::Divider => (fonts.body, 0, 0, 0, scale(10, dpi)),
            _ => (fonts.body, 0, 0, 0, 0),
        };
        let text =
            block_text(block).map(|s| Rc::new(TextLayout::new(dc, font, &s, width - left - right)));
        let height = top + text.as_deref().map_or(0, TextLayout::height) + bottom;
        Self {
            text,
            font,
            left,
            right,
            top,
            height,
        }
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn paint_card(
    canvas: &Canvas,
    dc: HDC,
    state: &mut ChatState,
    card_index: usize,
    card: &MessageCard,
    blocks: &[BlockLayout],
    rect: RECT,
) {
    let dpi = state.dpi;
    let p = state.palette;
    let hc = state.high_contrast;
    let pad_x = scale(16, dpi);
    let pad_y = scale(12, dpi);

    let (fill, border, dot_color) = if hc {
        (
            sys_rgb(COLOR_WINDOW),
            sys_rgb(COLOR_WINDOWTEXT),
            sys_rgb(COLOR_HIGHLIGHT),
        )
    } else if matches!(card.kind, MessageKind::Queued { .. }) {
        (p.warn_bg, p.warn_border, p.warn)
    } else if card.role == MessageRole::User {
        (p.user_bubble, p.user_bubble_border, p.accent)
    } else {
        let dot = match card.role {
            MessageRole::Assistant => p.accent,
            MessageRole::Tool => p.warn,
            _ => p.text_dim,
        };
        (p.assistant_card, p.assistant_card_border, dot)
    };
    let fg = if hc {
        sys_rgb(COLOR_WINDOWTEXT)
    } else {
        p.text
    };
    let dim = if hc {
        sys_rgb(COLOR_WINDOWTEXT)
    } else {
        p.text_dim
    };

    canvas.card(rect, scale(14, dpi), fill, border);

    let header_y = rect.top + pad_y;
    let header_h = scale(22, dpi);
    canvas.fill_circle(
        rect.left + pad_x + scale(4, dpi),
        header_y + header_h / 2,
        scale(4, dpi),
        dot_color,
    );
    canvas.draw_text(
        &card.role_label,
        RECT {
            left: rect.left + pad_x + scale(15, dpi),
            top: header_y,
            right: rect.right - pad_x - scale(64, dpi),
            bottom: header_y + header_h,
        },
        state.fonts.small_bold,
        dim,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );

    if !card.raw_text.trim().is_empty() {
        let copy_id = format!("msg:{}", card.id);
        let copied = state.is_copied(&copy_id);
        let btn_rect = RECT {
            left: rect.right - pad_x - scale(52, dpi),
            top: header_y,
            right: rect.right - pad_x,
            bottom: header_y + header_h,
        };
        let hovered = state.hover_index == Some(state.hits.len());
        if copied || hovered {
            canvas.fill_round_rect(
                btn_rect,
                scale(6, dpi),
                if copied { p.accent_soft } else { p.hover },
            );
        }
        canvas.draw_text(
            if copied { "已复制" } else { "复制" },
            btn_rect,
            state.fonts.small,
            if copied { p.accent } else { dim },
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
        state.hits.push(HitTarget {
            rect: btn_rect,
            action: HitAction::Copy {
                id: copy_id,
                text: card.raw_text.clone(),
            },
        });
    }

    let inner_left = rect.left + pad_x;
    let inner_right = rect.right - pad_x;
    let mut y = header_y + scale(30, dpi);
    let block_gap = scale(8, dpi);

    for (block_idx, (block, layout)) in card.blocks.iter().zip(blocks).enumerate() {
        let bh = layout.height;
        let rect = RECT {
            left: inner_left,
            top: y,
            right: inner_right,
            bottom: y + bh,
        };
        if rect.bottom > 0 && rect.top < state.viewport_height {
            paint_block(canvas, state, card, block_idx, block, rect, border);
            if let Some(text) = &layout.text {
                let top = y + layout.top;
                let area = RECT {
                    left: inner_left + layout.left,
                    top,
                    right: inner_right - layout.right,
                    bottom: top + text.height(),
                };
                if area.bottom > 0 && area.top < state.viewport_height {
                    let color = match block {
                        Block::Quote(_) if !hc => p.text_mid,
                        Block::CodeBlock { .. } if !hc => p.code_fg,
                        _ => fg,
                    };
                    let key = BlockKey(card_index, block_idx);
                    text.paint(
                        dc,
                        area,
                        layout.font,
                        color,
                        0..state.viewport_height,
                        text.selected(key, state.selection),
                    );
                    state.text_hits.push(TextHit {
                        area,
                        key,
                        text: Rc::clone(text),
                    });
                }
            }
        }
        y += bh + block_gap;
    }

    if !card.attachments.is_empty() {
        if !card.blocks.is_empty() {
            y += scale(2, dpi);
        }
        let chip_h = scale(28, dpi);
        let chip_gap = scale(6, dpi);
        for attachment in &card.attachments {
            let chip = RECT {
                left: inner_left,
                top: y,
                right: inner_right,
                bottom: y + chip_h,
            };
            let hovered = state.hover_index == Some(state.hits.len());
            let chip_bg = if hc {
                sys_rgb(COLOR_BTNFACE)
            } else if hovered {
                p.hover
            } else {
                p.surface_subtle
            };
            canvas.card(
                chip,
                scale(8, dpi),
                chip_bg,
                if hovered { p.accent_border } else { border },
            );
            canvas.draw_icon(
                Icon::Paperclip,
                chip.left + scale(14, dpi),
                chip.top + chip_h / 2,
                scale(13, dpi),
                p.accent,
            );
            let label = format!("{}  ·  {}", attachment.name, attachment.path);
            canvas.draw_text(
                &label,
                RECT {
                    left: chip.left + scale(28, dpi),
                    top: chip.top,
                    right: chip.right - scale(10, dpi),
                    bottom: chip.bottom,
                },
                state.fonts.small,
                fg,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            state.hits.push(HitTarget {
                rect: chip,
                action: HitAction::OpenAttachment,
            });
            y += chip_h + chip_gap;
        }
    }
}

#[allow(clippy::too_many_arguments)]
unsafe fn paint_block(
    canvas: &Canvas,
    state: &mut ChatState,
    card: &MessageCard,
    block_idx: usize,
    block: &Block,
    rect: RECT,
    border: super::theme::Rgb,
) {
    let dpi = state.dpi;
    let p = state.palette;
    let hc = state.high_contrast;
    match block {
        Block::Heading { .. } | Block::Paragraph(_) => {}
        Block::ListItem { marker, .. } => {
            let indent = scale(18, dpi);
            canvas.draw_text(
                marker,
                RECT {
                    left: rect.left,
                    top: rect.top,
                    right: rect.left + indent,
                    bottom: rect.top + scale(22, dpi),
                },
                state.fonts.body_bold,
                p.accent,
                DT_LEFT | DT_TOP | DT_SINGLELINE,
            );
        }
        Block::Quote(_) => {
            if !hc {
                canvas.fill_round_rect(rect, scale(8, dpi), p.quote_bg);
            }
            canvas.fill_round_rect(
                RECT {
                    left: rect.left,
                    top: rect.top + scale(3, dpi),
                    right: rect.left + scale(3, dpi),
                    bottom: rect.bottom - scale(3, dpi),
                },
                2,
                p.quote_bar,
            );
        }
        Block::Divider => {
            let mid = (rect.top + rect.bottom) / 2;
            canvas.draw_line(rect.left, mid, rect.right, mid, 1.0, border);
        }
        Block::CodeBlock { language, code } => {
            let head_h = scale(28, dpi);
            canvas.card(
                rect,
                scale(10, dpi),
                if hc { sys_rgb(COLOR_WINDOW) } else { p.code_bg },
                if hc { border } else { p.code_border },
            );
            canvas.fill_round_rect(
                RECT {
                    left: rect.left + 1,
                    top: rect.top + 1,
                    right: rect.right - 1,
                    bottom: rect.top + head_h,
                },
                scale(9, dpi),
                p.code_header,
            );
            let lang = if language.is_empty() {
                "code"
            } else {
                language
            };
            canvas.draw_text(
                lang,
                RECT {
                    left: rect.left + scale(12, dpi),
                    top: rect.top,
                    right: rect.right - scale(84, dpi),
                    bottom: rect.top + head_h,
                },
                state.fonts.small_bold,
                p.code_muted,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            let copy_id = format!("code:{}:{block_idx}", card.id);
            let copied = state.is_copied(&copy_id);
            let copy_rect = RECT {
                left: rect.right - scale(76, dpi),
                top: rect.top + scale(4, dpi),
                right: rect.right - scale(8, dpi),
                bottom: rect.top + head_h - scale(4, dpi),
            };
            let hovered = state.hover_index == Some(state.hits.len());
            canvas.fill_round_rect(
                copy_rect,
                scale(5, dpi),
                if copied {
                    p.accent
                } else if hovered {
                    p.code_border
                } else {
                    p.code_bg
                },
            );
            canvas.draw_text(
                if copied {
                    "已复制 ✓"
                } else {
                    "复制代码"
                },
                copy_rect,
                state.fonts.small,
                if copied { p.accent_fg } else { p.code_fg },
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
            state.hits.push(HitTarget {
                rect: copy_rect,
                action: HitAction::Copy {
                    id: copy_id,
                    text: code.clone(),
                },
            });
        }
    }
}

unsafe fn paint_scrollbar(canvas: &Canvas, state: &mut ChatState, w: i32, h: i32) {
    let max = state.max_scroll();
    if max <= 0 {
        state.thumb_rect = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        return;
    }
    let dpi = state.dpi;
    let margin = scale(6, dpi);
    let track_w = scale(7, dpi);
    let track_top = scale(8, dpi);
    let track_h = (h - scale(16, dpi)).max(1);
    let thumb_h = ((h as i64 * track_h as i64) / state.content_height.max(1) as i64)
        .clamp(scale(32, dpi) as i64, track_h as i64) as i32;
    let movable = (track_h - thumb_h).max(1);
    let thumb_top = track_top + ((state.scroll_y as i64 * movable as i64) / max as i64) as i32;
    let thumb = RECT {
        left: w - margin - track_w,
        top: thumb_top,
        right: w - margin,
        bottom: thumb_top + thumb_h,
    };
    state.thumb_rect = thumb;
    let color = if state.dragging_thumb || state.hover_thumb {
        state.palette.scrollbar_thumb_hover
    } else {
        state.palette.scrollbar_thumb
    };
    canvas.fill_round_rect(thumb, track_w / 2, color);
}
