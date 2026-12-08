//! Dialog-local state only: never borrow the owner Window in a modal callback.
use super::{read_control, wide};
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::WindowsAndMessaging::*,
};

#[repr(C, align(4))]
struct Template {
    dialog: DLGTEMPLATE,
    menu: u16,
    class: u16,
    title: u16,
}
struct Input {
    initial: String,
    result: Option<String>,
    drive: Option<fn(HWND)>,
    delete: bool,
    style: crate::ui::dialog_style::SubwindowStyle,
}
pub(super) struct Dialogs {
    pub rename: fn(HWND, &str) -> Result<Option<String>, String>,
    pub confirm: fn(HWND, &str) -> bool,
}
impl Default for Dialogs {
    fn default() -> Self {
        Self { rename, confirm }
    }
}
unsafe extern "system" fn procedure(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> isize {
    if message == WM_INITDIALOG {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, lp);
        let input = &*(lp as *const Input);
        if !create_controls(hwnd, input) {
            EndDialog(hwnd, -1);
            return 1;
        }
        if let Some(drive) = input.drive {
            drive(hwnd);
        }
        return 1;
    }
    if matches!(
        message,
        WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_DRAWITEM
    ) {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Input;
        if let Some(input) = ptr.as_ref() {
            return match message {
                WM_CTLCOLORDLG | WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT => {
                    input.style.color(message, wp)
                }
                WM_DRAWITEM => {
                    if input.delete {
                        input.style.draw_item(lp, &[], &[IDOK as usize])
                    } else {
                        input.style.draw_item(lp, &[IDOK as usize], &[])
                    }
                }
                _ => 0,
            };
        }
    }
    if message == WM_COMMAND {
        match wp as i32 & 0xffff {
            IDOK => {
                let text = read_control(GetDlgItem(hwnd, 100));
                let delete = (*(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Input)).delete;
                if !delete && crate::sessions::title(&text).is_err() {
                    SetWindowTextW(hwnd, wide("标题不能为空，请输入标题").as_ptr());
                } else {
                    let input = &mut *(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Input);
                    input.result = Some(text);
                    EndDialog(hwnd, IDOK as isize);
                }
                return 1;
            }
            IDCANCEL => {
                EndDialog(hwnd, 0);
                return 1;
            }
            _ => {}
        }
    }
    if message == WM_CLOSE {
        EndDialog(hwnd, 0);
        return 1;
    }
    0
}
unsafe fn create_controls(hwnd: HWND, input: &Input) -> bool {
    let delete = input.delete;
    for (id, class, text, x, y, w, style) in [
        (
            100,
            "EDIT",
            input.initial.as_str(),
            16,
            20,
            420,
            if delete {
                WS_BORDER
                    | WS_VSCROLL
                    | ES_MULTILINE as u32
                    | ES_AUTOVSCROLL as u32
                    | ES_READONLY as u32
            } else {
                WS_BORDER | ES_AUTOHSCROLL as u32
            },
        ),
        (
            IDOK,
            "BUTTON",
            if delete { "删除" } else { "确定" },
            240,
            96,
            90,
            if delete { 0 } else { BS_DEFPUSHBUTTON as u32 },
        ),
        (
            IDCANCEL,
            "BUTTON",
            "取消",
            346,
            96,
            90,
            if delete { BS_DEFPUSHBUTTON as u32 } else { 0 },
        ),
    ] {
        let control = CreateWindowExW(
            0,
            wide(class).as_ptr(),
            wide(text).as_ptr(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | style,
            x,
            y,
            w,
            if id == 100 && delete { 70 } else { 30 },
            hwnd,
            id as _,
            null_mut(),
            null(),
        );
        if control.is_null() {
            return false;
        }
        if class == "BUTTON" {
            input.style.style_button(control);
        } else {
            input.style.apply_font(control);
        }
        if id == 100 {
            if !crate::ui::text_edit::install(control) {
                return false;
            }
            SendMessageW(
                control,
                windows_sys::Win32::UI::Controls::EM_SETLIMITTEXT,
                0x7fff_fffe,
                0,
            );
        }
    }
    SetWindowTextW(
        hwnd,
        wide(if delete {
            "删除会话（不可撤销）"
        } else {
            "重命名会话"
        })
        .as_ptr(),
    );
    SendMessageW(
        hwnd,
        DM_SETDEFID,
        if delete { IDCANCEL } else { IDOK } as usize,
        0,
    );
    true
}
pub(super) fn rename(owner: HWND, initial: &str) -> Result<Option<String>, String> {
    show(owner, initial, false, None)
}
fn show(
    owner: HWND,
    initial: &str,
    delete: bool,
    drive: Option<fn(HWND)>,
) -> Result<Option<String>, String> {
    let template = Template {
        dialog: DLGTEMPLATE {
            style: WS_POPUP | WS_CAPTION | WS_SYSMENU | DS_MODALFRAME as u32,
            dwExtendedStyle: 0,
            cdit: 0,
            x: 20,
            y: 20,
            cx: 300,
            cy: 100,
        },
        menu: 0,
        class: 0,
        title: 0,
    };
    let mut input = Input {
        initial: initial.into(),
        result: None,
        drive,
        delete,
        style: unsafe { crate::ui::dialog_style::SubwindowStyle::new() },
    };
    let result = unsafe {
        DialogBoxIndirectParamW(
            null_mut(),
            &template.dialog,
            owner,
            Some(procedure),
            (&mut input as *mut Input) as isize,
        )
    };
    // Destroying an owner also destroys its owned dialog. Win32 can return -1
    // in this path even though creation succeeded; no operation may escape it.
    if !owner.is_null() && unsafe { IsWindow(owner) } == 0 {
        Ok(None)
    } else if result == -1 {
        Err("无法创建标题输入对话框".into())
    } else {
        Ok(input.result)
    }
}
pub(super) fn confirm(owner: HWND, title: &str) -> bool {
    show(
        owner,
        &format!("确定删除会话“{title}”？此操作不可撤销。"),
        true,
        None,
    )
    .is_ok_and(|result| result.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, sync::mpsc, time::Duration};
    thread_local! { static DESTROYED_DIALOG: Cell<HWND> = const { Cell::new(null_mut()) }; }
    fn destroy_owner(hwnd: HWND) {
        DESTROYED_DIALOG.with(|dialog| dialog.set(hwnd));
        unsafe {
            let owner = GetWindow(hwnd, GW_OWNER);
            assert!(!owner.is_null());
            assert_ne!(DestroyWindow(owner), 0);
        }
    }
    #[test]
    fn session_native_real_rename_owner_destroy_returns_without_orphan() {
        let owner = unsafe {
            CreateWindowExW(
                0,
                wide("STATIC").as_ptr(),
                wide("owner").as_ptr(),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                100,
                100,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            )
        };
        assert!(!owner.is_null());
        let thread_id = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
        let (done, receive) = mpsc::channel();
        let watchdog = std::thread::spawn(move || {
            if receive.recv_timeout(Duration::from_secs(5)).is_err() {
                unsafe {
                    PostThreadMessageW(thread_id, WM_QUIT, 0, 0);
                }
                return false;
            }
            true
        });
        let result = show(owner, "原始", false, Some(destroy_owner));
        let _ = done.send(());
        let returned_without_timeout = watchdog.join().unwrap();
        unsafe {
            assert_eq!(IsWindow(owner), 0);
            DESTROYED_DIALOG.with(|dialog| assert_eq!(IsWindow(dialog.get()), 0));
        }
        assert!(
            returned_without_timeout,
            "owner destruction left the modal loop hanging"
        );
        assert!(result.unwrap().is_none());
    }
    fn accept(hwnd: HWND) {
        unsafe {
            // Exercise the real edit and real button, including complete UTF-16.
            let text = " 完整🦀e\u{301} ".repeat(3000);
            SetWindowTextW(GetDlgItem(hwnd, 100), wide(&text).as_ptr());
            crate::ui::text_edit::assert_select_all(GetDlgItem(hwnd, 100));
            SendMessageW(GetDlgItem(hwnd, IDOK), BM_CLICK, 0, 0);
        }
    }
    fn cancel(hwnd: HWND) {
        unsafe {
            SendMessageW(GetDlgItem(hwnd, IDCANCEL), BM_CLICK, 0, 0);
        }
    }
    fn blank_then_accept(hwnd: HWND) {
        unsafe {
            SetWindowTextW(GetDlgItem(hwnd, 100), wide(" \u{3000}\t").as_ptr());
            SendMessageW(GetDlgItem(hwnd, IDOK), BM_CLICK, 0, 0);
            assert_ne!(IsWindow(hwnd), 0);
            assert_eq!(read_control(GetDlgItem(hwnd, 100)), " \u{3000}\t");
        }
        accept(hwnd);
    }
    fn delete(hwnd: HWND) {
        unsafe {
            assert_eq!(
                SendMessageW(hwnd, DM_GETDEFID, 0, 0) & 0xffff,
                IDCANCEL as isize
            );
            SendMessageW(GetDlgItem(hwnd, IDOK), BM_CLICK, 0, 0);
        }
    }
    #[test]
    fn session_native_real_input_confirm_and_cancel_without_clipboard() {
        let result = show(null_mut(), "原始", false, Some(accept)).unwrap();
        assert_eq!(result.unwrap(), " 完整🦀e\u{301} ".repeat(3000));
        assert_eq!(
            show(null_mut(), "原始", false, Some(blank_then_accept))
                .unwrap()
                .unwrap(),
            " 完整🦀e\u{301} ".repeat(3000)
        );
        assert!(show(null_mut(), "原始", false, Some(cancel))
            .unwrap()
            .is_none());
        assert!(show(null_mut(), "确定删除？", true, Some(cancel))
            .unwrap()
            .is_none());
        assert!(show(null_mut(), "确定删除？", true, Some(delete))
            .unwrap()
            .is_some());
    }
}
