#[path = "dialogs.rs"]
mod dialogs;
#[path = "image.rs"]
mod image;

use super::{kind, read_text, PreviewKind};
pub use dialogs::choose_directory;
use image::Image;
use std::{
    path::Path,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{GetLastError, SetLastError, HWND, LPARAM, LRESULT, WPARAM},
    Graphics::Gdi::{
        BeginPaint, DrawTextW, EndPaint, FillRect, GetStockObject, GetSysColorBrush,
        InvalidateRect, COLOR_WINDOW, DEFAULT_GUI_FONT, DT_CENTER, DT_NOPREFIX, DT_SINGLELINE,
        DT_VCENTER,
    },
    System::LibraryLoader::GetModuleHandleW,
    UI::{Controls::EM_SETLIMITTEXT, Input::KeyboardAndMouse::SetFocus, WindowsAndMessaging::*},
};

const MAX_TEXT_BYTES: usize = 8 * 1024 * 1024;
const EDIT_ID: usize = 1;

struct Window {
    edit: HWND,
    image: Option<Image>,
    owned: bool,
    edit_failed: bool,
}

pub(super) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

pub struct Prepared {
    path: std::path::PathBuf,
    text: Option<String>,
    image: Option<Image>,
    pdf: bool,
}

pub fn prepare_path(path: std::path::PathBuf) -> Result<Prepared, String> {
    let mut result = Prepared {
        path: path.clone(),
        text: None,
        image: None,
        pdf: false,
    };
    match kind(&path) {
        PreviewKind::Text => {
            let text = read_text(&path, MAX_TEXT_BYTES)?;
            if text.contains('\0') {
                return Err("文本包含 NUL，原生 EDIT 无法无损显示".into());
            }
            // EDIT requires CRLF. Normalize lone CR/LF without doubling existing CRLF.
            let text = text
                .replace("\r\n", "\n")
                .replace('\r', "\n")
                .replace('\n', "\r\n");
            result.text = Some(text);
        }
        PreviewKind::Image => result.image = Some(Image::load(&path)?),
        PreviewKind::Pdf => result.pdf = true,
        PreviewKind::Unsupported => return Err("不支持此文件类型；HTML 仅支持源码预览".into()),
    }
    Ok(result)
}

pub fn open_prepared(owner: HWND, prepared: Prepared) -> Result<(), String> {
    if prepared.pdf {
        crate::tray::open_target(owner, &prepared.path)
    } else {
        create_window(
            owner,
            &prepared.path,
            prepared.text.as_deref(),
            prepared.image,
        )
        .map(|_| ())
    }
}

unsafe fn register_class() -> Result<Vec<u16>, String> {
    let name = wide("miniQ.Win7.NativePreview");
    let instance = GetModuleHandleW(null());
    if instance.is_null() {
        return Err("无法获取预览窗口模块".into());
    }
    let mut existing = WNDCLASSW::default();
    if GetClassInfoW(instance, name.as_ptr(), &mut existing) != 0 {
        return Ok(name);
    }
    let class = WNDCLASSW {
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(procedure),
        hInstance: instance,
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        hbrBackground: GetSysColorBrush(COLOR_WINDOW),
        lpszClassName: name.as_ptr(),
        ..Default::default()
    };
    if RegisterClassW(&class) == 0 {
        return Err(format!("注册预览窗口失败：{}", GetLastError()));
    }
    Ok(name)
}

fn create_window(
    owner: HWND,
    path: &Path,
    text: Option<&str>,
    image: Option<Image>,
) -> Result<HWND, String> {
    let mut state = Box::new(Window {
        edit: null_mut(),
        image,
        owned: false,
        edit_failed: false,
    });
    let mut title: Vec<u16> = {
        use std::os::windows::ffi::OsStrExt;
        path.as_os_str().encode_wide().collect()
    };
    title.extend(wide(if text.is_some() {
        " — miniQ 源码 / 文本（只读）"
    } else {
        " — miniQ 图片（GIF 显示首帧）"
    }));
    unsafe {
        let class = register_class()?;
        let pointer = &mut *state as *mut Window;
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            900,
            680,
            owner,
            null_mut(),
            GetModuleHandleW(null()),
            pointer.cast(),
        );
        if hwnd.is_null() {
            return Err(format!("创建预览窗口失败：{}", GetLastError()));
        }
        // Until setup succeeds the local Box owns state. WM_NCDESTROY only detaches it.
        if let Some(text) = text {
            if let Err(error) = create_editor(hwnd, pointer, text) {
                DestroyWindow(hwnd);
                return Err(error);
            }
        }
        state.owned = true;
        // No message-dispatching call between ownership transfer and into_raw.
        let _ = Box::into_raw(state);
        ShowWindow(hwnd, SW_SHOWNORMAL);
        BringWindowToTop(hwnd);
        SetForegroundWindow(hwnd);
        Ok(hwnd)
    }
}

unsafe fn create_editor(hwnd: HWND, state: *mut Window, text: &str) -> Result<(), String> {
    let edit = CreateWindowExW(
        WS_EX_CLIENTEDGE,
        wide("EDIT").as_ptr(),
        null(),
        WS_CHILD
            | WS_VISIBLE
            | WS_TABSTOP
            | WS_VSCROLL
            | WS_HSCROLL
            | ES_MULTILINE as u32
            | ES_READONLY as u32
            | ES_AUTOVSCROLL as u32
            | ES_AUTOHSCROLL as u32,
        0,
        0,
        0,
        0,
        hwnd,
        EDIT_ID as _,
        GetModuleHandleW(null()),
        null(),
    );
    if edit.is_null() {
        return Err(format!("创建只读文本控件失败：{}", GetLastError()));
    }
    (*state).edit = edit;
    if !crate::ui::text_edit::install(edit) {
        return Err("设置文本预览快捷键失败".into());
    }
    SendMessageW(
        edit,
        WM_SETFONT,
        GetStockObject(DEFAULT_GUI_FONT) as usize,
        0,
    );
    SendMessageW(edit, EM_SETLIMITTEXT, 0x7fff_fffe, 0);
    let buffer = wide(text);
    let loaded = SetWindowTextW(edit, buffer.as_ptr());
    if loaded == 0
        || (*state).edit_failed
        || GetWindowTextLengthW(edit) as usize != buffer.len() - 1
    {
        return Err("原生 EDIT 无法完整载入此文本（最多 8 MiB UTF-8）；未显示截断内容".into());
    }
    layout(hwnd, edit);
    Ok(())
}

unsafe fn layout(hwnd: HWND, edit: HWND) {
    if edit.is_null() {
        return;
    }
    let mut rect = std::mem::zeroed();
    if GetClientRect(hwnd, &mut rect) != 0 {
        MoveWindow(
            edit,
            0,
            0,
            (rect.right - rect.left).max(0),
            (rect.bottom - rect.top).max(0),
            1,
        );
    }
}

unsafe fn paint(hwnd: HWND, pointer: *const Window) {
    let mut paint = std::mem::zeroed();
    let dc = BeginPaint(hwnd, &mut paint);
    if !dc.is_null() {
        let mut area = std::mem::zeroed();
        GetClientRect(hwnd, &mut area);
        FillRect(dc, &area, GetSysColorBrush(COLOR_WINDOW));
        if let Some(image) = &(*pointer).image {
            if !image.draw(dc, &area) {
                let error = wide("图片绘制失败，无法显示预览");
                DrawTextW(
                    dc,
                    error.as_ptr(),
                    (error.len() - 1) as i32,
                    &mut area,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
            }
        }
    }
    EndPaint(hwnd, &paint);
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE {
        let create = &*(lparam as *const CREATESTRUCTW);
        SetLastError(0);
        let previous = SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
        return if previous == 0 && GetLastError() != 0 {
            0
        } else {
            1
        };
    }
    let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Window;
    if message == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        if !pointer.is_null() && (*pointer).owned {
            drop(Box::from_raw(pointer));
        }
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    if pointer.is_null() {
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    // Copy handles before reentrant Win32 calls; never hold &mut Window across dispatch.
    match message {
        WM_SIZE => {
            let edit = (*pointer).edit;
            layout(hwnd, edit);
            InvalidateRect(hwnd, null(), 0);
            0
        }
        WM_SETFOCUS => {
            let edit = (*pointer).edit;
            if !edit.is_null() {
                SetFocus(edit);
            }
            0
        }
        WM_COMMAND if wparam & 0xffff == EDIT_ID => {
            let notification = (wparam >> 16) as u32;
            if notification == EN_ERRSPACE || notification == EN_MAXTEXT {
                (*pointer).edit_failed = true;
            }
            0
        }
        WM_PAINT => {
            paint(hwnd, pointer);
            0
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        // Closing a preview must never post WM_QUIT to the shared UI loop.
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_native_window_is_owned_visible_and_destroyed_on_close() {
        unsafe {
            let owner = CreateWindowExW(
                0,
                wide("STATIC").as_ptr(),
                wide("preview owner").as_ptr(),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                320,
                240,
                null_mut(),
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            );
            assert!(!owner.is_null());
            ShowWindow(owner, SW_SHOW);

            let preview = create_window(owner, Path::new("preview.txt"), Some("text"), None)
                .expect("native preview should open");
            assert_eq!(GetWindow(preview, GW_OWNER), owner);
            assert_ne!(IsWindowVisible(preview), 0);
            crate::ui::text_edit::assert_select_all(GetDlgItem(preview, EDIT_ID as i32));

            SendMessageW(preview, WM_CLOSE, 0, 0);
            assert_eq!(IsWindow(preview), 0);
            assert_ne!(IsWindow(owner), 0);
            DestroyWindow(owner);
        }
    }
}
