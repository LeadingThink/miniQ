use std::{os::windows::ffi::OsStrExt, path::Path, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::RECT,
    Graphics::{Gdi::HDC, GdiPlus as gd},
};

struct Runtime(usize);

impl Runtime {
    fn start() -> Result<Self, String> {
        let input = gd::GdiplusStartupInput {
            GdiplusVersion: 1,
            SuppressExternalCodecs: 1,
            ..Default::default()
        };
        let mut token = 0;
        let status = unsafe { gd::GdiplusStartup(&mut token, &input, null_mut()) };
        if status != gd::Ok {
            return Err(format!("启动 GDI+ 失败：{status}"));
        }
        Ok(Self(token))
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        unsafe {
            gd::GdiplusShutdown(self.0);
        }
    }
}

pub(super) struct Image {
    pointer: *mut gd::GpImage,
    width: u32,
    height: u32,
    _runtime: Runtime,
}

// Exclusive ownership is transferred from a decode worker to the UI; no shared calls.
unsafe impl Send for Image {}

impl Image {
    pub(super) fn load(path: &Path) -> Result<Self, String> {
        let runtime = Runtime::start()?;
        let filename: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut image = Self {
            pointer: null_mut(),
            width: 0,
            height: 0,
            _runtime: runtime,
        };
        let status = unsafe { gd::GdipLoadImageFromFile(filename.as_ptr(), &mut image.pointer) };
        if status != gd::Ok || image.pointer.is_null() {
            return Err(format!("无法解码图片：GDI+ {status}"));
        }
        let width_status = unsafe { gd::GdipGetImageWidth(image.pointer, &mut image.width) };
        let height_status = unsafe { gd::GdipGetImageHeight(image.pointer, &mut image.height) };
        if width_status != gd::Ok
            || height_status != gd::Ok
            || image.width == 0
            || image.height == 0
        {
            return Err("无法读取有效的图片尺寸".into());
        }
        Ok(image)
    }

    pub(super) fn draw(&self, dc: HDC, area: &RECT) -> bool {
        let available_width = (area.right - area.left).max(0);
        let available_height = (area.bottom - area.top).max(0);
        if available_width == 0 || available_height == 0 {
            return true;
        }
        let scale = (available_width as f64 / self.width as f64)
            .min(available_height as f64 / self.height as f64);
        let width = ((self.width as f64 * scale).round() as i32).clamp(1, available_width);
        let height = ((self.height as f64 * scale).round() as i32).clamp(1, available_height);
        let mut pointer = null_mut();
        let status = unsafe { gd::GdipCreateFromHDC(dc, &mut pointer) };
        let graphics = Graphics(pointer);
        if status != gd::Ok || graphics.0.is_null() {
            return false;
        }
        unsafe {
            if gd::GdipSetInterpolationMode(graphics.0, gd::InterpolationModeHighQualityBicubic)
                != gd::Ok
            {
                return false;
            }
            gd::GdipDrawImageRectI(
                graphics.0,
                self.pointer,
                area.left + (available_width - width) / 2,
                area.top + (available_height - height) / 2,
                width,
                height,
            ) == gd::Ok
        }
    }
}

impl Drop for Image {
    fn drop(&mut self) {
        // Dispose before the runtime field shuts GDI+ down, including failed loads.
        if !self.pointer.is_null() {
            unsafe {
                gd::GdipDisposeImage(self.pointer);
            }
        }
    }
}

struct Graphics(*mut gd::GpGraphics);

impl Drop for Graphics {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                gd::GdipDeleteGraphics(self.0);
            }
        }
    }
}
