use super::{absolute_coordinate, unicode_batches, BmpLayout};
use std::{fs::File, io::Write, mem::size_of, path::Path, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{GetLastError, SetLastError},
    Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject,
        GetDC, GetDIBits, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER,
        BI_RGB, CAPTUREBLT, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, SRCCOPY,
    },
    UI::{
        Input::KeyboardAndMouse::{
            SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT,
            KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, MOUSEINPUT, MOUSEEVENTF_ABSOLUTE,
            MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK,
        },
        WindowsAndMessaging::{
            GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
            SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
        },
    },
};

fn win32_error(operation: &str) -> String {
    let code = unsafe { GetLastError() };
    if code == 0 {
        format!("{operation} 失败（Win32 未提供错误码；输入可能受 UIPI 限制）")
    } else {
        format!("{operation} 失败: {}", std::io::Error::from_raw_os_error(code as i32))
    }
}

struct DesktopRect { x: i32, y: i32, width: i32, height: i32 }

impl DesktopRect {
    fn get() -> Result<Self, String> {
        let rect = unsafe {
            Self {
                x: GetSystemMetrics(SM_XVIRTUALSCREEN),
                y: GetSystemMetrics(SM_YVIRTUALSCREEN),
                width: GetSystemMetrics(SM_CXVIRTUALSCREEN),
                height: GetSystemMetrics(SM_CYVIRTUALSCREEN),
            }
        };
        if rect.width <= 0 || rect.height <= 0 {
            return Err("无法获取有效虚拟屏幕尺寸".into());
        }
        Ok(rect)
    }
}

struct ScreenDc(HDC);

impl ScreenDc {
    fn new() -> Result<Self, String> {
        unsafe {
            SetLastError(0);
            let dc = GetDC(null_mut());
            if dc.is_null() { return Err(win32_error("GetDC")); }
            Ok(Self(dc))
        }
    }
}

impl Drop for ScreenDc {
    fn drop(&mut self) {
        unsafe { ReleaseDC(null_mut(), self.0); }
    }
}

// Own both resources so even a failed deselect destroys the DC BEFORE the bitmap.
struct CaptureDc { dc: HDC, bitmap: HBITMAP, previous: HGDIOBJ }

fn invalid_object(object: HGDIOBJ) -> bool {
    object.is_null() || object == (-1isize) as HGDIOBJ
}

impl CaptureDc {
    fn new(screen: &ScreenDc, width: i32, height: i32) -> Result<Self, String> {
        unsafe {
            SetLastError(0);
            let dc = CreateCompatibleDC(screen.0);
            if dc.is_null() { return Err(win32_error("CreateCompatibleDC")); }
            let mut capture = Self { dc, bitmap: null_mut(), previous: null_mut() };
            SetLastError(0);
            capture.bitmap = CreateCompatibleBitmap(screen.0, width, height);
            if capture.bitmap.is_null() { return Err(win32_error("CreateCompatibleBitmap")); }
            SetLastError(0);
            let previous = SelectObject(dc, capture.bitmap);
            if invalid_object(previous) { return Err(win32_error("SelectObject(bitmap)")); }
            capture.previous = previous;
            Ok(capture)
        }
    }

    fn deselect(&mut self) -> Result<(), String> {
        unsafe {
            SetLastError(0);
            if invalid_object(SelectObject(self.dc, self.previous)) {
                return Err(win32_error("SelectObject(deselect)"));
            }
        }
        self.previous = null_mut();
        Ok(())
    }
}

impl Drop for CaptureDc {
    fn drop(&mut self) {
        unsafe {
            if !self.previous.is_null() { SelectObject(self.dc, self.previous); }
            DeleteDC(self.dc);
            if !self.bitmap.is_null() { DeleteObject(self.bitmap); }
        }
    }
}

pub fn screenshot_to_file(path: &Path) -> Result<(), String> {
    let rect = DesktopRect::get()?;
    let layout = BmpLayout::new(rect.width, rect.height)?;
    let mut pixels = Vec::new();
    pixels.try_reserve_exact(layout.pixel_bytes)
        .map_err(|error| format!("分配截图缓冲区失败: {error}"))?;
    pixels.resize(layout.pixel_bytes, 0u8);
    {
        let screen = ScreenDc::new()?;
        let mut capture = CaptureDc::new(&screen, rect.width, rect.height)?;
        unsafe {
            SetLastError(0);
            if BitBlt(capture.dc, 0, 0, rect.width, rect.height, screen.0,
                rect.x, rect.y, SRCCOPY | CAPTUREBLT) == 0 {
                return Err(win32_error("BitBlt"));
            }
        }
        // GetDIBits requires that its bitmap is not selected into ANY DC.
        capture.deselect()?;
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: rect.width,
                biHeight: -rect.height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: layout.pixel_bytes as u32,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            SetLastError(0);
            let lines = GetDIBits(screen.0, capture.bitmap, 0, rect.height as u32,
                pixels.as_mut_ptr().cast(), &mut info, DIB_RGB_COLORS);
            if lines != rect.height {
                return Err(format!("{}；读取 {lines}/{} 行", win32_error("GetDIBits"), rect.height));
            }
        }
    }
    // Serialize explicitly: BITMAPFILEHEADER is packed and must not be cast to bytes.
    let mut file = File::create(path).map_err(|error| format!("创建 BMP 失败: {error}"))?;
    file.write_all(&layout.header(rect.width, rect.height))
        .and_then(|_| file.write_all(&pixels))
        .and_then(|_| file.flush())
        .map_err(|error| format!("写入 BMP 失败: {error}"))
}

fn mouse_input(dx: i32, dy: i32, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dy, dwFlags: flags, ..Default::default() } },
    }
}

fn unicode_input(unit: u16, key_up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wScan: unit,
                dwFlags: KEYEVENTF_UNICODE | if key_up { KEYEVENTF_KEYUP } else { 0 },
                ..Default::default()
            },
        },
    }
}

fn send_inputs(inputs: &[INPUT]) -> Result<(), String> {
    if inputs.is_empty() { return Ok(()); }
    let count = u32::try_from(inputs.len()).map_err(|_| "输入事件数超出 u32 范围")?;
    let size = i32::try_from(size_of::<INPUT>()).map_err(|_| "INPUT 结构大小超出 i32 范围")?;
    unsafe {
        SetLastError(0);
        let sent = SendInput(count, inputs.as_ptr(), size);
        if sent == count { return Ok(()); }
        let mut error = format!("{}；已注入 {sent}/{count} 个事件，不重放已发送内容", win32_error("SendInput"));
        // Paired down/up events can be cut in half. Release only the last down;
        // never retry the full batch, which would duplicate text or clicks.
        if sent > 0 && sent < count {
            let mut last = inputs[sent as usize - 1];
            let release = if last.r#type == INPUT_KEYBOARD {
                let mut key = last.Anonymous.ki;
                let down = key.dwFlags & KEYEVENTF_KEYUP == 0;
                key.dwFlags |= KEYEVENTF_KEYUP;
                last.Anonymous = INPUT_0 { ki: key };
                down
            } else if last.r#type == INPUT_MOUSE {
                let mut mouse = last.Anonymous.mi;
                let down = mouse.dwFlags & MOUSEEVENTF_LEFTDOWN != 0;
                mouse.dwFlags = MOUSEEVENTF_LEFTUP;
                last.Anonymous = INPUT_0 { mi: mouse };
                down
            } else { false };
            if release {
                SetLastError(0);
                if SendInput(1, &last, size) != 1 {
                    error.push_str(&format!("；释放按键也失败: {}", win32_error("SendInput(key up)")));
                }
            }
        }
        Err(error)
    }
}

pub fn move_cursor(x: i32, y: i32) -> Result<(), String> {
    let rect = DesktopRect::get()?;
    let dx = absolute_coordinate(x, rect.x, rect.width)?;
    let dy = absolute_coordinate(y, rect.y, rect.height)?;
    send_inputs(&[mouse_input(dx, dy,
        MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK)])
}

pub fn click_left() -> Result<(), String> {
    send_inputs(&[
        mouse_input(0, 0, MOUSEEVENTF_LEFTDOWN),
        mouse_input(0, 0, MOUSEEVENTF_LEFTUP),
    ])
}

pub fn type_text(text: &str) -> Result<(), String> {
    unicode_batches(text, |units| {
        let mut inputs = [INPUT::default(); 256];
        for (index, &unit) in units.iter().enumerate() {
            inputs[index * 2] = unicode_input(unit, false);
            inputs[index * 2 + 1] = unicode_input(unit, true);
        }
        send_inputs(&inputs[..units.len() * 2])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unicode_events_use_scan_units_and_zero_virtual_key() {
        for unit in [0, 0x4e2d, 0xd83d, 0xde00] {
            for key_up in [false, true] {
                let input = unicode_input(unit, key_up);
                assert_eq!(input.r#type, INPUT_KEYBOARD);
                let key = unsafe { input.Anonymous.ki };
                assert_eq!(key.wVk, 0);
                assert_eq!(key.wScan, unit);
                assert_eq!(key.dwFlags,
                    KEYEVENTF_UNICODE | if key_up { KEYEVENTF_KEYUP } else { 0 });
                assert_eq!(key.time, 0);
                assert_eq!(key.dwExtraInfo, 0);
            }
        }
    }

    #[test]
    fn mouse_events_preserve_coordinates_and_flags() {
        let flags = MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK;
        let input = mouse_input(123, 456, flags);
        assert_eq!(input.r#type, INPUT_MOUSE);
        let mouse = unsafe { input.Anonymous.mi };
        assert_eq!((mouse.dx, mouse.dy), (123, 456));
        assert_eq!(mouse.dwFlags, flags);
        assert_eq!(mouse.mouseData, 0);
        assert_eq!(mouse.time, 0);
        assert_eq!(mouse.dwExtraInfo, 0);
    }
}