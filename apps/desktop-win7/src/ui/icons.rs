//! Crisp anti-aliased GDI+ vector glyphs for Win7 custom-drawn buttons and cards.

use super::{paint::Canvas, theme::Rgb};
use windows_sys::Win32::Foundation::RECT;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Brand,
    Plus,
    Refresh,
    Search,
    Sparkles,
    Settings,
    Paperclip,
    Shield,
    Send,
    Stop,
    Rename,
    Trash,
    Sun,
    Moon,
    History,
    Copy,
    Check,
}

impl Canvas {
    pub unsafe fn draw_icon(&self, icon: Icon, cx: i32, cy: i32, size: i32, color: Rgb) {
        let r = (size / 2).max(4);
        let stroke = (size as f32 / 9.0).clamp(1.4, 2.2);
        match icon {
            Icon::Brand => {
                self.fill_circle(cx, cy, r, color);
                self.fill_circle(
                    cx - r / 3,
                    cy - r / 6,
                    (r / 4).max(2),
                    Rgb::new(255, 255, 255),
                );
                self.fill_circle(
                    cx + r / 3,
                    cy - r / 6,
                    (r / 4).max(2),
                    Rgb::new(255, 255, 255),
                );
            }
            Icon::Plus => {
                self.draw_line(cx - r + 2, cy, cx + r - 2, cy, stroke, color);
                self.draw_line(cx, cy - r + 2, cx, cy + r - 2, stroke, color);
            }
            Icon::Refresh => {
                self.draw_circle_outline(cx, cy, r - 2, stroke, color);
                self.draw_line(cx + r - 3, cy - r + 2, cx + r - 1, cy - 1, stroke, color);
                self.draw_line(cx + r - 5, cy - 1, cx + r - 1, cy - 1, stroke, color);
            }
            Icon::Search => {
                let cr = (r * 2 / 3).max(3);
                self.draw_circle_outline(cx - 1, cy - 1, cr, stroke, color);
                self.draw_line(
                    cx + cr - 2,
                    cy + cr - 2,
                    cx + r - 1,
                    cy + r - 1,
                    stroke,
                    color,
                );
            }
            Icon::Sparkles => {
                self.draw_line(cx, cy - r + 1, cx, cy + r - 1, stroke, color);
                self.draw_line(cx - r + 1, cy, cx + r - 1, cy, stroke, color);
                let d = (r / 2).max(2);
                self.draw_line(cx - d, cy - d, cx + d, cy + d, stroke * 0.8, color);
                self.draw_line(cx + d, cy - d, cx - d, cy + d, stroke * 0.8, color);
            }
            Icon::Settings => {
                self.draw_circle_outline(cx, cy, (r / 2).max(2), stroke, color);
                for (dx, dy) in [(0, -r + 1), (0, r - 1), (-r + 1, 0), (r - 1, 0)] {
                    self.draw_line(cx + dx / 2, cy + dy / 2, cx + dx, cy + dy, stroke, color);
                }
            }
            Icon::Paperclip => {
                let rect = RECT {
                    left: cx - r / 2,
                    top: cy - r + 2,
                    right: cx + r / 2 + 1,
                    bottom: cy + r - 1,
                };
                self.stroke_round_rect(rect, r / 2, stroke, color);
                self.draw_line(cx, cy - r / 2, cx, cy + r / 2, stroke, color);
            }
            Icon::Shield => {
                self.draw_line(cx, cy - r + 1, cx + r - 2, cy - r / 3, stroke, color);
                self.draw_line(
                    cx + r - 2,
                    cy - r / 3,
                    cx + r - 3,
                    cy + r / 3,
                    stroke,
                    color,
                );
                self.draw_line(cx + r - 3, cy + r / 3, cx, cy + r - 1, stroke, color);
                self.draw_line(cx, cy + r - 1, cx - r + 3, cy + r / 3, stroke, color);
                self.draw_line(
                    cx - r + 3,
                    cy + r / 3,
                    cx - r + 2,
                    cy - r / 3,
                    stroke,
                    color,
                );
                self.draw_line(cx - r + 2, cy - r / 3, cx, cy - r + 1, stroke, color);
            }
            Icon::Send => {
                self.draw_line(cx - r + 2, cy, cx + r - 2, cy, stroke, color);
                self.draw_line(cx + 1, cy - r + 3, cx + r - 2, cy, stroke, color);
                self.draw_line(cx + 1, cy + r - 3, cx + r - 2, cy, stroke, color);
            }
            Icon::Stop => {
                let half = (r * 2 / 3).max(3);
                self.fill_round_rect(
                    RECT {
                        left: cx - half,
                        top: cy - half,
                        right: cx + half + 1,
                        bottom: cy + half + 1,
                    },
                    2,
                    color,
                );
            }
            Icon::Rename => {
                self.draw_line(
                    cx - r + 2,
                    cy + r - 2,
                    cx + r - 2,
                    cy - r + 2,
                    stroke,
                    color,
                );
                self.draw_line(
                    cx - r + 2,
                    cy + r - 2,
                    cx - r + 5,
                    cy + r - 2,
                    stroke,
                    color,
                );
            }
            Icon::Trash => {
                self.draw_line(
                    cx - r + 2,
                    cy - r / 2,
                    cx + r - 2,
                    cy - r / 2,
                    stroke,
                    color,
                );
                let box_rect = RECT {
                    left: cx - r + 3,
                    top: cy - r / 2,
                    right: cx + r - 2,
                    bottom: cy + r - 1,
                };
                self.stroke_round_rect(box_rect, 2, stroke, color);
            }
            Icon::Sun => {
                self.draw_circle_outline(cx, cy, (r / 2).max(3), stroke, color);
                for (dx, dy) in [(0, -r + 1), (0, r - 1), (-r + 1, 0), (r - 1, 0)] {
                    self.draw_line(
                        cx + dx * 2 / 3,
                        cy + dy * 2 / 3,
                        cx + dx,
                        cy + dy,
                        stroke,
                        color,
                    );
                }
            }
            Icon::Moon => {
                self.draw_circle_outline(cx, cy, r - 2, stroke, color);
                self.fill_circle(
                    cx + r / 3,
                    cy - r / 4,
                    (r / 2).max(2),
                    Rgb::new(0x1A, 0x1E, 0x23),
                );
            }
            Icon::History => {
                self.draw_circle_outline(cx, cy, r - 2, stroke, color);
                self.draw_line(cx, cy - r / 2, cx, cy, stroke, color);
                self.draw_line(cx, cy, cx + r / 2, cy + 1, stroke, color);
            }
            Icon::Copy => {
                let back = RECT {
                    left: cx - r + 2,
                    top: cy - r + 2,
                    right: cx + r / 2,
                    bottom: cy + r / 2,
                };
                let front = RECT {
                    left: cx - r / 3,
                    top: cy - r / 3,
                    right: cx + r - 1,
                    bottom: cy + r - 1,
                };
                self.stroke_round_rect(back, 2, stroke * 0.9, color);
                self.stroke_round_rect(front, 2, stroke * 0.9, color);
            }
            Icon::Check => {
                self.draw_line(cx - r + 2, cy, cx - 1, cy + r - 3, stroke, color);
                self.draw_line(cx - 1, cy + r - 3, cx + r - 2, cy - r + 3, stroke, color);
            }
        }
    }
}
