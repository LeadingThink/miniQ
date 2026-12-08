//! Shared custom-drawn styling helper for auxiliary windows and modal dialogs.

use super::{
    paint::{FontSet, GdiPlusSession},
    theme::{ButtonVariant, Palette, ThemeMode},
    widgets::{draw_owner_button, install_hover, ButtonSpec},
};
use std::{
    ptr::{null, null_mut},
    sync::atomic::{AtomicU8, Ordering},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, RECT, WPARAM},
    Graphics::Gdi::*,
    UI::{
        Controls::{DRAWITEMSTRUCT, ODT_BUTTON},
        WindowsAndMessaging::*,
    },
};

static THEME_MODE: AtomicU8 = AtomicU8::new(0);

pub fn current_mode() -> ThemeMode {
    if THEME_MODE.load(Ordering::Relaxed) == 1 {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    }
}

pub fn set_mode(mode: ThemeMode) {
    THEME_MODE.store(
        match mode {
            ThemeMode::Light => 0,
            ThemeMode::Dark => 1,
        },
        Ordering::Relaxed,
    );
}

#[repr(C)]
struct HighContrast {
    size: u32,
    flags: u32,
    scheme: *mut u16,
}

fn is_high_contrast() -> bool {
    let mut hc = HighContrast {
        size: std::mem::size_of::<HighContrast>() as u32,
        flags: 0,
        scheme: null_mut(),
    };
    unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.size,
            (&mut hc as *mut HighContrast).cast(),
            0,
        ) != 0
            && hc.flags & 1 != 0
    }
}

pub struct SubwindowStyle {
    _gdiplus: Option<GdiPlusSession>,
    pub dpi: i32,
    pub palette: Palette,
    pub fonts: FontSet,
    pub high_contrast: bool,
    canvas_brush: HBRUSH,
    surface_brush: HBRUSH,
}

impl SubwindowStyle {
    pub unsafe fn new() -> Self {
        let gdiplus = GdiPlusSession::start();
        let dc = GetDC(null_mut());
        let dpi = if dc.is_null() {
            96
        } else {
            GetDeviceCaps(dc, LOGPIXELSY as i32).max(96)
        };
        if !dc.is_null() {
            ReleaseDC(null_mut(), dc);
        }
        let palette = Palette::for_mode(current_mode());
        let high_contrast = is_high_contrast();
        let canvas_brush = CreateSolidBrush(if high_contrast {
            GetSysColor(COLOR_BTNFACE)
        } else {
            palette.canvas.colorref()
        });
        let surface_brush = CreateSolidBrush(if high_contrast {
            GetSysColor(COLOR_WINDOW)
        } else {
            palette.surface.colorref()
        });
        Self {
            _gdiplus: gdiplus,
            dpi,
            palette,
            fonts: FontSet::new(dpi),
            high_contrast,
            canvas_brush,
            surface_brush,
        }
    }

    pub unsafe fn apply_font(&self, hwnd: HWND) {
        SendMessageW(hwnd, WM_SETFONT, self.fonts.body as usize, 1);
    }

    pub unsafe fn style_button(&self, hwnd: HWND) {
        self.apply_font(hwnd);
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        if (style & 0x0f) != BS_AUTOCHECKBOX as u32 {
            SetWindowLongPtrW(
                hwnd,
                GWL_STYLE,
                ((style & !0x0f) | BS_OWNERDRAW as u32) as isize,
            );
            install_hover(hwnd);
        }
    }

    pub unsafe fn erase(&self, wparam: WPARAM, hwnd: HWND) -> isize {
        let mut rect: RECT = std::mem::zeroed();
        GetClientRect(hwnd, &mut rect);
        FillRect(wparam as HDC, &rect, self.canvas_brush);
        1
    }

    pub unsafe fn color(&self, message: u32, wparam: WPARAM) -> isize {
        let dc = wparam as HDC;
        let is_surface = matches!(message, WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX);
        if self.high_contrast {
            let bg = GetSysColor(if is_surface {
                COLOR_WINDOW
            } else {
                COLOR_BTNFACE
            });
            let fg = GetSysColor(if is_surface {
                COLOR_WINDOWTEXT
            } else {
                COLOR_BTNTEXT
            });
            SetBkColor(dc, bg);
            SetTextColor(dc, fg);
            return if is_surface {
                self.surface_brush as isize
            } else {
                self.canvas_brush as isize
            };
        }
        let bg = if is_surface {
            self.palette.surface.colorref()
        } else {
            self.palette.canvas.colorref()
        };
        SetBkColor(dc, bg);
        SetTextColor(dc, self.palette.text.colorref());
        if is_surface {
            self.surface_brush as isize
        } else {
            self.canvas_brush as isize
        }
    }

    pub unsafe fn draw_item(
        &self,
        lparam: LPARAM,
        primary_ids: &[usize],
        danger_ids: &[usize],
    ) -> isize {
        let dis = &*(lparam as *const DRAWITEMSTRUCT);
        if dis.CtlType != ODT_BUTTON {
            return 0;
        }
        let id = dis.CtlID as usize;
        let variant = if primary_ids.contains(&id) {
            ButtonVariant::Primary
        } else if danger_ids.contains(&id) {
            ButtonVariant::Danger
        } else {
            ButtonVariant::Secondary
        };
        let label = read_text(dis.hwndItem);
        draw_owner_button(
            dis,
            ButtonSpec {
                variant,
                icon: None,
                badge: None,
                badge_warn: false,
                align_left: false,
                surface_bg: self.palette.canvas,
            },
            &label,
            &self.palette,
            &self.fonts,
            self.dpi,
            self.high_contrast,
        );
        1
    }

    pub unsafe fn redraw_button(hwnd: HWND) {
        InvalidateRect(hwnd, null(), 0);
    }
}

impl Drop for SubwindowStyle {
    fn drop(&mut self) {
        unsafe {
            for brush in [self.canvas_brush, self.surface_brush] {
                if !brush.is_null() {
                    DeleteObject(brush as _);
                }
            }
        }
    }
}

fn read_text(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd).max(0) as usize;
        let mut buf = vec![0u16; len + 1];
        let copied = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32).max(0) as usize;
        String::from_utf16_lossy(&buf[..copied])
    }
}
