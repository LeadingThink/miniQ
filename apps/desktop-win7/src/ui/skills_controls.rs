use super::*;
use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
use windows_sys::Win32::UI::Controls::EM_SETLIMITTEXT;

const SPLITTER_CLASS: &str = "miniQ.Win7.SkillSplitter";

pub(super) unsafe fn create(hwnd: HWND, state: &mut State) -> bool {
    let splitter_class = wide(SPLITTER_CLASS);
    let splitter_spec = WNDCLASSW {
        lpfnWndProc: Some(splitter_procedure),
        hInstance: GetModuleHandleW(null()),
        hCursor: LoadCursorW(null_mut(), IDC_SIZEWE),
        hbrBackground: GetSysColorBrush(COLOR_3DFACE),
        lpszClassName: splitter_class.as_ptr(),
        ..Default::default()
    };
    RegisterClassW(&splitter_spec);
    let base = WS_CHILD | WS_VISIBLE | WS_TABSTOP;
    let edit = base | WS_BORDER | WS_VSCROLL | ES_MULTILINE as u32 | ES_AUTOVSCROLL as u32;
    for (id, class, title, style) in [
        (
            LIST,
            "LISTBOX",
            "",
            base | WS_BORDER
                | WS_VSCROLL
                | WS_HSCROLL
                | LBS_NOTIFY as u32
                | LBS_NOINTEGRALHEIGHT as u32,
        ),
        (EDIT, "EDIT", "", edit | ES_WANTRETURN as u32),
        (
            INFO,
            "EDIT",
            "保存到 miniQ 后可跨项目复用。导入目录会同时复制其中的模板和脚本；压缩包请先解压。",
            edit | ES_READONLY as u32,
        ),
        (STATUS, "EDIT", "", edit | ES_READONLY as u32),
        (REFRESH, "BUTTON", "刷新列表", base),
        (IMPORT, "BUTTON", "导入技能目录", base),
        (IMPORT_FILE, "BUTTON", "导入 SKILL.md", base),
        (DISTILL, "BUTTON", "总结本次会话", base),
        (SAVE, "BUTTON", "保存到 miniQ", base),
        (USE, "BUTTON", "插入会话调用", base),
        (ENABLE, "BUTTON", "启用技能", base),
        (DISABLE, "BUTTON", "停用技能", base),
        (SPLITTER, SPLITTER_CLASS, "", WS_CHILD | WS_VISIBLE),
    ] {
        let control = CreateWindowExW(
            0,
            wide(class).as_ptr(),
            wide(title).as_ptr(),
            style,
            0,
            0,
            0,
            0,
            hwnd,
            id as _,
            GetModuleHandleW(null()),
            null(),
        );
        if control.is_null() {
            return false;
        }
        if class == "BUTTON" {
            state.style.style_button(control);
        } else {
            state.style.apply_font(control);
        }
        if class == "EDIT" {
            if !crate::ui::text_edit::install(control) {
                return false;
            }
            SendMessageW(control, EM_SETLIMITTEXT, 0x7fff_fffe, 0);
        }
        state.controls.push((id, control));
    }
    resize(hwnd, state);
    state.sync();
    true
}
pub(super) unsafe fn resize(hwnd: HWND, state: &State) {
    let mut rect = std::mem::zeroed();
    GetClientRect(hwnd, &mut rect);
    for item in crate::ui::skill_layout::bounds(rect.right, rect.bottom, state.list_width) {
        MoveWindow(
            state.control(item.id),
            item.x,
            item.y,
            item.width,
            item.height,
            1,
        );
    }
}

unsafe extern "system" fn splitter_procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_LBUTTONDOWN => {
            let mut point = POINT { x: 0, y: 0 };
            GetCursorPos(&mut point);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, point.x as isize + 1);
            SetCapture(hwnd);
            SetCursor(LoadCursorW(null_mut(), IDC_SIZEWE));
            0
        }
        WM_MOUSEMOVE if GetCapture() == hwnd && GetWindowLongPtrW(hwnd, GWLP_USERDATA) != 0 => {
            let mut point = POINT { x: 0, y: 0 };
            GetCursorPos(&mut point);
            let previous = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as i32 - 1;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, point.x as isize + 1);
            let parent = GetParent(hwnd);
            SendMessageW(
                parent,
                WM_SKILL_SPLITTER_MOVED,
                0,
                (point.x - previous) as LPARAM,
            );
            0
        }
        WM_LBUTTONUP => {
            if GetWindowLongPtrW(hwnd, GWLP_USERDATA) != 0 {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                ReleaseCapture();
            }
            0
        }
        WM_CAPTURECHANGED => {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            0
        }
        WM_SETCURSOR => {
            SetCursor(LoadCursorW(null_mut(), IDC_SIZEWE));
            1
        }
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}
pub(super) fn choose_skill_file(owner: HWND) -> Result<Option<PathBuf>, String> {
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let mut buffer = vec![0u16; 32768];
    let filter = wide("技能定义 (SKILL.md)\0SKILL.md\0\0");
    let title = wide("选择 SKILL.md（同时导入同目录的模板和脚本）");
    let mut dialog = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFile: buffer.as_mut_ptr(),
        nMaxFile: buffer.len() as u32,
        lpstrFilter: filter.as_ptr(),
        lpstrTitle: title.as_ptr(),
        Flags: OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        let error = unsafe { CommDlgExtendedError() };
        return if error == 0 {
            Ok(None)
        } else {
            Err(format!("选择技能文件失败：0x{error:08X}"))
        };
    }
    let length = buffer
        .iter()
        .position(|c| *c == 0)
        .ok_or("系统返回的路径未终止")?;
    Ok(Some(PathBuf::from(OsString::from_wide(&buffer[..length]))))
}
