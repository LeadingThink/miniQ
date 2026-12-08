//! Double-buffered GDI/GDI+ vector painting primitives for Win7 SP1 custom-drawn UI.

pub use super::icons::Icon;
use super::{layout::scale, theme::Rgb};
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::RECT,
    Graphics::{Gdi::*, GdiPlus as gd},
};

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

pub struct GdiPlusSession(usize);

impl GdiPlusSession {
    pub fn start() -> Option<Self> {
        let input = gd::GdiplusStartupInput {
            GdiplusVersion: 1,
            SuppressExternalCodecs: 1,
            ..Default::default()
        };
        let mut token = 0;
        let status = unsafe { gd::GdiplusStartup(&mut token, &input, null_mut()) };
        if status == gd::Ok {
            Some(Self(token))
        } else {
            None
        }
    }
}

impl Drop for GdiPlusSession {
    fn drop(&mut self) {
        unsafe {
            gd::GdiplusShutdown(self.0);
        }
    }
}

pub struct FontSet {
    pub brand: HFONT,
    pub heading: HFONT,
    pub subheading: HFONT,
    pub body: HFONT,
    pub body_bold: HFONT,
    pub small: HFONT,
    pub small_bold: HFONT,
    pub mono: HFONT,
}

impl FontSet {
    pub unsafe fn new(dpi: i32) -> Self {
        let ui_font = |size: i32, weight: i32| {
            // Microsoft YaHei is built into Windows 7 SP1 and renders crisp CJK ClearType.
            let handle = CreateFontW(
                -scale(size, dpi),
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                CLEARTYPE_QUALITY as u32,
                0,
                wide("Microsoft YaHei").as_ptr(),
            );
            if handle.is_null() {
                GetStockObject(DEFAULT_GUI_FONT) as HFONT
            } else {
                handle
            }
        };
        let mono_font = |size: i32| {
            let handle = CreateFontW(
                -scale(size, dpi),
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                CLEARTYPE_QUALITY as u32,
                0,
                wide("Consolas").as_ptr(),
            );
            if handle.is_null() {
                ui_font(size, 400)
            } else {
                handle
            }
        };
        Self {
            brand: ui_font(22, 700),
            heading: ui_font(17, 600),
            subheading: ui_font(15, 600),
            body: ui_font(14, 400),
            body_bold: ui_font(14, 600),
            small: ui_font(12, 400),
            small_bold: ui_font(12, 600),
            mono: mono_font(13),
        }
    }
}

impl Drop for FontSet {
    fn drop(&mut self) {
        let default = unsafe { GetStockObject(DEFAULT_GUI_FONT) as HFONT };
        for font in [
            self.brand,
            self.heading,
            self.subheading,
            self.body,
            self.body_bold,
            self.small,
            self.small_bold,
            self.mono,
        ] {
            if !font.is_null() && font != default {
                unsafe {
                    DeleteObject(font as _);
                }
            }
        }
    }
}

/// Offscreen memory bitmap buffer for flicker-free rendering.
pub struct Buffer {
    pub dc: HDC,
    bitmap: HBITMAP,
    previous: HGDIOBJ,
    pub width: i32,
    pub height: i32,
}

impl Buffer {
    pub unsafe fn new(target: HDC, width: i32, height: i32) -> Option<Self> {
        let width = width.max(1);
        let height = height.max(1);
        let dc = CreateCompatibleDC(target);
        if dc.is_null() {
            return None;
        }
        let bitmap = CreateCompatibleBitmap(target, width, height);
        if bitmap.is_null() {
            DeleteDC(dc);
            return None;
        }
        let previous = SelectObject(dc, bitmap as _);
        Some(Self {
            dc,
            bitmap,
            previous,
            width,
            height,
        })
    }

    pub unsafe fn blit(&self, target: HDC, dst_x: i32, dst_y: i32) {
        BitBlt(
            target,
            dst_x,
            dst_y,
            self.width,
            self.height,
            self.dc,
            0,
            0,
            SRCCOPY,
        );
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.previous);
            DeleteObject(self.bitmap as _);
            DeleteDC(self.dc);
        }
    }
}

pub struct Canvas {
    dc: HDC,
    graphics: *mut gd::GpGraphics,
}

impl Canvas {
    pub unsafe fn new(dc: HDC) -> Self {
        let mut graphics = null_mut();
        if gd::GdipCreateFromHDC(dc, &mut graphics) == gd::Ok && !graphics.is_null() {
            let _ = gd::GdipSetSmoothingMode(graphics, gd::SmoothingModeHighQuality);
        } else {
            graphics = null_mut();
        }
        Self { dc, graphics }
    }

    pub unsafe fn fill_rect(&self, rect: RECT, color: Rgb) {
        let brush = CreateSolidBrush(color.colorref());
        if !brush.is_null() {
            FillRect(self.dc, &rect, brush);
            DeleteObject(brush as _);
        }
    }

    pub unsafe fn fill_round_rect(&self, rect: RECT, radius: i32, color: Rgb) {
        self.fill_round_rect_alpha(rect, radius, color, 255);
    }

    pub unsafe fn fill_round_rect_alpha(&self, rect: RECT, radius: i32, color: Rgb, alpha: u8) {
        let w = rect.right - rect.left;
        let h = rect.bottom - rect.top;
        if w <= 0 || h <= 0 {
            return;
        }
        if self.graphics.is_null() || radius <= 0 {
            self.fill_rect(rect, color);
            return;
        }
        let Some(path) = RoundedPath::new(rect, radius) else {
            self.fill_rect(rect, color);
            return;
        };
        let mut brush: *mut gd::GpSolidFill = null_mut();
        if gd::GdipCreateSolidFill(color.argb(alpha), &mut brush) == gd::Ok && !brush.is_null() {
            let _ = gd::GdipFillPath(self.graphics, brush.cast::<gd::GpBrush>(), path.0);
            let _ = gd::GdipDeleteBrush(brush.cast::<gd::GpBrush>());
        }
    }

    pub unsafe fn stroke_round_rect(&self, rect: RECT, radius: i32, width: f32, color: Rgb) {
        let w = rect.right - rect.left;
        let h = rect.bottom - rect.top;
        if w <= 1 || h <= 1 || self.graphics.is_null() {
            return;
        }
        let inset = RECT {
            left: rect.left,
            top: rect.top,
            right: rect.right - 1,
            bottom: rect.bottom - 1,
        };
        let Some(path) = RoundedPath::new(inset, radius) else {
            return;
        };
        let mut pen: *mut gd::GpPen = null_mut();
        if gd::GdipCreatePen1(color.argb(255), width, gd::UnitPixel, &mut pen) == gd::Ok
            && !pen.is_null()
        {
            let _ = gd::GdipDrawPath(self.graphics, pen, path.0);
            let _ = gd::GdipDeletePen(pen);
        }
    }

    pub unsafe fn card(&self, rect: RECT, radius: i32, fill: Rgb, border: Rgb) {
        self.fill_round_rect(rect, radius, fill);
        self.stroke_round_rect(rect, radius, 1.0, border);
    }

    pub unsafe fn fill_circle(&self, cx: i32, cy: i32, radius: i32, color: Rgb) {
        if self.graphics.is_null() || radius <= 0 {
            return;
        }
        let mut brush: *mut gd::GpSolidFill = null_mut();
        if gd::GdipCreateSolidFill(color.argb(255), &mut brush) == gd::Ok && !brush.is_null() {
            let _ = gd::GdipFillEllipseI(
                self.graphics,
                brush.cast::<gd::GpBrush>(),
                cx - radius,
                cy - radius,
                radius * 2,
                radius * 2,
            );
            let _ = gd::GdipDeleteBrush(brush.cast::<gd::GpBrush>());
        }
    }

    pub unsafe fn draw_line(&self, x1: i32, y1: i32, x2: i32, y2: i32, width: f32, color: Rgb) {
        if self.graphics.is_null() {
            return;
        }
        let mut pen: *mut gd::GpPen = null_mut();
        if gd::GdipCreatePen1(color.argb(255), width, gd::UnitPixel, &mut pen) == gd::Ok
            && !pen.is_null()
        {
            let _ = gd::GdipDrawLineI(self.graphics, pen, x1, y1, x2, y2);
            let _ = gd::GdipDeletePen(pen);
        }
    }

    pub unsafe fn draw_circle_outline(
        &self,
        cx: i32,
        cy: i32,
        radius: i32,
        width: f32,
        color: Rgb,
    ) {
        if self.graphics.is_null() || radius <= 0 {
            return;
        }
        let mut pen: *mut gd::GpPen = null_mut();
        if gd::GdipCreatePen1(color.argb(255), width, gd::UnitPixel, &mut pen) == gd::Ok
            && !pen.is_null()
        {
            let _ = gd::GdipDrawEllipseI(
                self.graphics,
                pen,
                cx - radius,
                cy - radius,
                radius * 2,
                radius * 2,
            );
            let _ = gd::GdipDeletePen(pen);
        }
    }

    pub unsafe fn draw_text(
        &self,
        text: &str,
        mut rect: RECT,
        font: HFONT,
        color: Rgb,
        flags: u32,
    ) {
        let prev_font = SelectObject(self.dc, font as _);
        let prev_mode = SetBkMode(self.dc, TRANSPARENT as i32);
        let prev_color = SetTextColor(self.dc, color.colorref());
        let wide_text = wide(text);
        let len = wide_text.len().saturating_sub(1) as i32;
        DrawTextW(
            self.dc,
            wide_text.as_ptr(),
            len,
            &mut rect,
            flags | DT_NOPREFIX,
        );
        SetTextColor(self.dc, prev_color);
        SetBkMode(self.dc, prev_mode);
        SelectObject(self.dc, prev_font);
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        if !self.graphics.is_null() {
            unsafe {
                let _ = gd::GdipDeleteGraphics(self.graphics);
            }
        }
    }
}

struct RoundedPath(*mut gd::GpPath);

impl RoundedPath {
    unsafe fn new(rect: RECT, radius: i32) -> Option<Self> {
        let w = (rect.right - rect.left).max(1);
        let h = (rect.bottom - rect.top).max(1);
        let d = (radius * 2).min(w).min(h).max(2);
        let mut path = null_mut();
        if gd::GdipCreatePath(gd::FillModeAlternate, &mut path) != gd::Ok || path.is_null() {
            return None;
        }
        let x = rect.left;
        let y = rect.top;
        let _ = gd::GdipAddPathArcI(path, x, y, d, d, 180.0, 90.0);
        let _ = gd::GdipAddPathArcI(path, x + w - d, y, d, d, 270.0, 90.0);
        let _ = gd::GdipAddPathArcI(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
        let _ = gd::GdipAddPathArcI(path, x, y + h - d, d, d, 90.0, 90.0);
        let _ = gd::GdipClosePathFigure(path);
        Some(Self(path))
    }
}

impl Drop for RoundedPath {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = gd::GdipDeletePath(self.0);
            }
        }
    }
}

pub unsafe fn measure_text(
    dc: HDC,
    text: &str,
    max_width: i32,
    font: HFONT,
    flags: u32,
) -> (i32, i32) {
    if text.is_empty() {
        return (0, 0);
    }
    let prev = SelectObject(dc, font as _);
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: max_width.max(16),
        bottom: 0,
    };
    let wide_text = wide(text);
    let len = wide_text.len().saturating_sub(1) as i32;
    DrawTextW(
        dc,
        wide_text.as_ptr(),
        len,
        &mut rect,
        flags | DT_CALCRECT | DT_NOPREFIX,
    );
    SelectObject(dc, prev);
    (rect.right - rect.left, rect.bottom - rect.top)
}

pub unsafe fn line_height(dc: HDC, font: HFONT) -> i32 {
    measure_text(dc, "中文Ag", 400, font, DT_SINGLELINE)
        .1
        .max(14)
}
