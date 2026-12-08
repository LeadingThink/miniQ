//! Custom-drawn reusable Win32 widgets: rounded buttons, hover tracking, session rows & clipboard.

use super::{
    layout::scale,
    paint::{wide, Buffer, Canvas, FontSet, Icon},
    theme::{ButtonVariant, Palette, Rgb},
};
use std::{
    cell::RefCell,
    collections::HashSet,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{GlobalFree, HWND, LPARAM, LRESULT, RECT, WPARAM},
    Graphics::Gdi::*,
    System::{
        DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
        Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE},
    },
    UI::{
        Controls::{DRAWITEMSTRUCT, ODS_DISABLED, ODS_FOCUS, ODS_SELECTED},
        Input::KeyboardAndMouse::{TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

const HOVER_SUBCLASS_ID: usize = 0x4D51_01;
const CF_UNICODETEXT_FMT: u32 = 13;

thread_local! {
    static HOVERED_WINDOWS: RefCell<HashSet<isize>> = RefCell::new(HashSet::new());
}

pub fn is_hovered(hwnd: HWND) -> bool {
    HOVERED_WINDOWS.with(|set| set.borrow().contains(&(hwnd as isize)))
}

pub unsafe fn install_hover(hwnd: HWND) {
    let _ = SetWindowSubclass(hwnd, Some(hover_proc), HOVER_SUBCLASS_ID, 0);
}

unsafe extern "system" fn hover_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    _data: usize,
) -> LRESULT {
    match message {
        WM_MOUSEMOVE => {
            let added = HOVERED_WINDOWS.with(|set| set.borrow_mut().insert(hwnd as isize));
            if added {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                TrackMouseEvent(&mut tme);
                InvalidateRect(hwnd, null(), 0);
            }
        }
        WM_MOUSELEAVE => {
            if HOVERED_WINDOWS.with(|set| set.borrow_mut().remove(&(hwnd as isize))) {
                InvalidateRect(hwnd, null(), 0);
            }
        }
        WM_SETCURSOR => {
            let hand = LoadCursorW(null_mut(), IDC_HAND);
            if !hand.is_null() {
                SetCursor(hand);
                return 1;
            }
        }
        WM_NCDESTROY => {
            HOVERED_WINDOWS.with(|set| set.borrow_mut().remove(&(hwnd as isize)));
            RemoveWindowSubclass(hwnd, Some(hover_proc), id);
        }
        _ => {}
    }
    DefSubclassProc(hwnd, message, wparam, lparam)
}

#[derive(Debug, Clone, Copy)]
pub struct ButtonSpec {
    pub variant: ButtonVariant,
    pub icon: Option<Icon>,
    pub badge: Option<u32>,
    pub badge_warn: bool,
    pub align_left: bool,
    pub surface_bg: Rgb,
}

pub unsafe fn draw_owner_button(
    dis: &DRAWITEMSTRUCT,
    spec: ButtonSpec,
    label: &str,
    palette: &Palette,
    fonts: &FontSet,
    dpi: i32,
    high_contrast: bool,
) {
    let w = (dis.rcItem.right - dis.rcItem.left).max(1);
    let h = (dis.rcItem.bottom - dis.rcItem.top).max(1);
    let hovered = is_hovered(dis.hwndItem);
    let pressed = (dis.itemState & ODS_SELECTED) != 0;
    let disabled = (dis.itemState & ODS_DISABLED) != 0;
    let focused = (dis.itemState & ODS_FOCUS) != 0;

    let Some(buffer) = Buffer::new(dis.hDC, w, h) else {
        return;
    };
    let canvas = Canvas::new(buffer.dc);
    let full = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };

    if high_contrast {
        let bg = sys_rgb(if pressed {
            COLOR_HIGHLIGHT
        } else {
            COLOR_BTNFACE
        });
        let fg = sys_rgb(if disabled {
            COLOR_GRAYTEXT
        } else if pressed {
            COLOR_HIGHLIGHTTEXT
        } else {
            COLOR_BTNTEXT
        });
        canvas.fill_rect(full, bg);
        canvas.stroke_round_rect(full, scale(6, dpi), 1.0, fg);
        canvas.draw_text(
            label,
            full,
            fonts.body,
            fg,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
        buffer.blit(dis.hDC, dis.rcItem.left, dis.rcItem.top);
        return;
    }

    canvas.fill_rect(full, spec.surface_bg);

    let (fill, border, fg) = button_colors(spec.variant, palette, hovered, pressed, disabled);
    let radius = match spec.variant {
        ButtonVariant::Pill => h / 2,
        _ => scale(8, dpi),
    };
    if let Some(bg) = fill {
        canvas.fill_round_rect(full, radius, bg);
    }
    if let Some(bd) = border {
        canvas.stroke_round_rect(full, radius, 1.0, bd);
    }
    if focused && !disabled {
        let inset = RECT {
            left: 1,
            top: 1,
            right: w - 1,
            bottom: h - 1,
        };
        canvas.stroke_round_rect(inset, (radius - 1).max(2), 1.2, palette.accent);
    }

    let font = match spec.variant {
        ButtonVariant::Primary | ButtonVariant::Nav => fonts.body_bold,
        ButtonVariant::Pill => fonts.small_bold,
        _ => fonts.small_bold,
    };

    let pad_x = scale(10, dpi);
    let icon_size = scale(14, dpi);
    let mut text_rect = RECT {
        left: pad_x,
        top: 0,
        right: w - pad_x,
        bottom: h,
    };

    if let Some(count) = spec.badge.filter(|&c| c > 0) {
        let badge_text = if count > 99 {
            "99+".into()
        } else {
            count.to_string()
        };
        let badge_h = scale(18, dpi);
        let badge_w = scale(20, dpi).max(scale(8, dpi) * badge_text.len() as i32 + scale(10, dpi));
        let badge_rect = RECT {
            left: (w - pad_x - badge_w).max(pad_x),
            top: (h - badge_h) / 2,
            right: w - pad_x,
            bottom: (h + badge_h) / 2,
        };
        let badge_bg = if spec.badge_warn {
            palette.warn
        } else {
            palette.accent
        };
        canvas.fill_round_rect(badge_rect, badge_h / 2, badge_bg);
        canvas.draw_text(
            &badge_text,
            badge_rect,
            fonts.small_bold,
            palette.accent_fg,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
        text_rect.right = (badge_rect.left - scale(6, dpi)).max(text_rect.left);
    }

    if let Some(icon) = spec.icon {
        if label.is_empty() {
            canvas.draw_icon(icon, w / 2, h / 2, icon_size, fg);
        } else if spec.align_left {
            let icon_cx = text_rect.left + icon_size / 2;
            canvas.draw_icon(icon, icon_cx, h / 2, icon_size, fg);
            text_rect.left += icon_size + scale(8, dpi);
            canvas.draw_text(
                label,
                text_rect,
                font,
                fg,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        } else {
            let (tw, _) = super::paint::measure_text(buffer.dc, label, w, font, DT_SINGLELINE);
            let gap = scale(6, dpi);
            let total = icon_size + gap + tw;
            let start_x = ((text_rect.left + text_rect.right - total) / 2).max(text_rect.left);
            canvas.draw_icon(icon, start_x + icon_size / 2, h / 2, icon_size, fg);
            text_rect.left = start_x + icon_size + gap;
            canvas.draw_text(
                label,
                text_rect,
                font,
                fg,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        }
    } else {
        let align = if spec.align_left { DT_LEFT } else { DT_CENTER };
        canvas.draw_text(
            label,
            text_rect,
            font,
            fg,
            align | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
    }

    buffer.blit(dis.hDC, dis.rcItem.left, dis.rcItem.top);
}

fn button_colors(
    variant: ButtonVariant,
    p: &Palette,
    hovered: bool,
    pressed: bool,
    disabled: bool,
) -> (Option<Rgb>, Option<Rgb>, Rgb) {
    if disabled {
        return match variant {
            ButtonVariant::Primary => (Some(p.border), None, p.text_dim),
            ButtonVariant::Ghost | ButtonVariant::Nav => (None, None, p.text_dim),
            _ => (Some(p.surface_subtle), Some(p.border), p.text_dim),
        };
    }
    match variant {
        ButtonVariant::Primary => {
            let bg = if pressed {
                p.accent_pressed
            } else if hovered {
                p.accent_hover
            } else {
                p.accent
            };
            (Some(bg), None, p.accent_fg)
        }
        ButtonVariant::Secondary | ButtonVariant::Pill => {
            let bg = if pressed {
                p.active
            } else if hovered {
                p.hover
            } else {
                p.surface
            };
            let bd = if hovered { p.border_strong } else { p.border };
            (Some(bg), Some(bd), p.text)
        }
        ButtonVariant::Nav => {
            let bg = if pressed {
                Some(p.active)
            } else if hovered {
                Some(p.hover)
            } else {
                Some(p.surface)
            };
            let bd = Some(if hovered { p.border_strong } else { p.border });
            (bg, bd, p.text)
        }
        ButtonVariant::Ghost => {
            let bg = if pressed {
                Some(p.active)
            } else if hovered {
                Some(p.hover)
            } else {
                None
            };
            (bg, None, p.text_mid)
        }
        ButtonVariant::Danger => {
            let bg = if pressed {
                p.danger_border
            } else if hovered {
                p.danger_bg
            } else {
                p.surface
            };
            let bd = if hovered || pressed {
                p.danger_border
            } else {
                p.border
            };
            (Some(bg), Some(bd), p.danger)
        }
    }
}

pub unsafe fn draw_session_item(
    dis: &DRAWITEMSTRUCT,
    title: &str,
    palette: &Palette,
    fonts: &FontSet,
    dpi: i32,
    high_contrast: bool,
) {
    let w = (dis.rcItem.right - dis.rcItem.left).max(1);
    let h = (dis.rcItem.bottom - dis.rcItem.top).max(1);
    let selected = (dis.itemState & ODS_SELECTED) != 0;

    let Some(buffer) = Buffer::new(dis.hDC, w, h) else {
        return;
    };
    let canvas = Canvas::new(buffer.dc);
    let full = RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };

    if high_contrast {
        let bg = sys_rgb(if selected {
            COLOR_HIGHLIGHT
        } else {
            COLOR_WINDOW
        });
        let fg = sys_rgb(if selected {
            COLOR_HIGHLIGHTTEXT
        } else {
            COLOR_WINDOWTEXT
        });
        canvas.fill_rect(full, bg);
        let text_rect = RECT {
            left: scale(10, dpi),
            top: 0,
            right: w - scale(8, dpi),
            bottom: h,
        };
        canvas.draw_text(
            title,
            text_rect,
            fonts.body,
            fg,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        buffer.blit(dis.hDC, dis.rcItem.left, dis.rcItem.top);
        return;
    }

    canvas.fill_rect(full, palette.sidebar);
    let pad_y = scale(2, dpi);
    let card = RECT {
        left: scale(2, dpi),
        top: pad_y,
        right: w - scale(4, dpi),
        bottom: h - pad_y,
    };

    if selected {
        canvas.fill_round_rect(card, scale(8, dpi), palette.active);
        let bar = RECT {
            left: card.left + scale(4, dpi),
            top: card.top + scale(8, dpi),
            right: card.left + scale(7, dpi),
            bottom: card.bottom - scale(8, dpi),
        };
        canvas.fill_round_rect(bar, scale(2, dpi), palette.accent);
    }

    let text_rect = RECT {
        left: card.left + scale(14, dpi),
        top: card.top,
        right: card.right - scale(10, dpi),
        bottom: card.bottom,
    };
    let font = if selected {
        fonts.body_bold
    } else {
        fonts.body
    };
    let fg = if selected {
        palette.text
    } else {
        palette.text_mid
    };
    canvas.draw_text(
        title,
        text_rect,
        font,
        fg,
        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
    );

    buffer.blit(dis.hDC, dis.rcItem.left, dis.rcItem.top);
}

pub unsafe fn sys_rgb(index: i32) -> Rgb {
    let color = GetSysColor(index);
    Rgb::new(
        (color & 0xFF) as u8,
        ((color >> 8) & 0xFF) as u8,
        ((color >> 16) & 0xFF) as u8,
    )
}

pub fn copy_text_to_clipboard(owner: HWND, text: &str) -> bool {
    let utf16 = wide(text);
    let bytes = utf16.len() * std::mem::size_of::<u16>();
    unsafe {
        if OpenClipboard(owner) == 0 {
            return false;
        }
        let memory = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if memory.is_null() {
            CloseClipboard();
            return false;
        }
        let locked = GlobalLock(memory) as *mut u16;
        if locked.is_null() {
            GlobalFree(memory);
            CloseClipboard();
            return false;
        }
        std::ptr::copy_nonoverlapping(utf16.as_ptr(), locked, utf16.len());
        GlobalUnlock(memory);
        EmptyClipboard();
        let ok = !SetClipboardData(CF_UNICODETEXT_FMT, memory as _).is_null();
        if !ok {
            GlobalFree(memory);
        }
        CloseClipboard();
        ok
    }
}
