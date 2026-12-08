use super::{command, create_controls, layout, tray, Window};
use crate::ui::chat_view::WM_CHAT_COPIED;
use std::{cell::Cell, ptr::null};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    Graphics::Gdi::InvalidateRect,
    UI::{
        Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT},
        WindowsAndMessaging::*,
    },
};

thread_local! {
    static DISPATCHING_STATE: Cell<bool> = const { Cell::new(false) };
    static INSTALL_EXIT_PENDING: Cell<bool> = const { Cell::new(false) };
}
struct DispatchGuard;
impl DispatchGuard {
    fn enter() -> Option<Self> {
        DISPATCHING_STATE.with(|busy| if busy.replace(true) { None } else { Some(Self) })
    }
}
impl Drop for DispatchGuard {
    fn drop(&mut self) {
        DISPATCHING_STATE.with(|busy| busy.set(false));
    }
}
fn touches_state(message: u32) -> bool {
    matches!(
        message,
        WM_CREATE
            | WM_SIZE
            | WM_TIMER
            | WM_COMMAND
            | WM_SETTINGCHANGE
            | WM_SYSCOLORCHANGE
            | WM_GETMINMAXINFO
            | WM_ERASEBKGND
            | WM_PAINT
            | WM_DRAWITEM
            | WM_MEASUREITEM
            | WM_CTLCOLORSTATIC
            | WM_CTLCOLOREDIT
            | WM_CTLCOLORLISTBOX
            | WM_CHAT_COPIED
    )
}
pub(super) unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE {
        SetWindowLongPtrW(
            hwnd,
            GWLP_USERDATA,
            (*(lparam as *const CREATESTRUCTW)).lpCreateParams as isize,
        );
    }
    let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Window;
    if message == WM_NCDESTROY {
        INSTALL_EXIT_PENDING.with(|pending| pending.set(false));
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    if pointer.is_null() {
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    if message == crate::install::EXIT_MESSAGE {
        // A modal picker can be running inside a guarded &mut Window call.
        // Do not destroy its owner until that call has returned. The existing
        // periodic timer retries even for a hidden window, without a post flood.
        INSTALL_EXIT_PENDING.with(|pending| pending.set(true));
        crate::install::request_ui_exit();
        return 0;
    }
    if message == WM_TIMER
        && INSTALL_EXIT_PENDING.with(Cell::get)
        && !DISPATCHING_STATE.with(Cell::get)
    {
        INSTALL_EXIT_PENDING.with(|pending| pending.set(false));
        DestroyWindow(hwnd);
        return 0;
    }
    // Controls/modal pickers dispatch synchronously: never borrow state twice.
    // Lifecycle messages bypass the guard so destruction always terminates the loop.
    let _guard = if touches_state(message) {
        match DispatchGuard::enter() {
            Some(guard) => Some(guard),
            None => return DefWindowProcW(hwnd, message, wparam, lparam),
        }
    } else {
        None
    };
    match message {
        WM_CREATE => {
            if create_controls(hwnd, &mut *pointer) {
                0
            } else {
                -1
            }
        }
        WM_SIZE => {
            layout(hwnd, &*pointer);
            0
        }
        WM_TIMER => {
            (*pointer).poll(hwnd);
            0
        }
        WM_COMMAND => {
            command(hwnd, &mut *pointer, wparam);
            (*pointer).sync_controls();
            0
        }
        WM_GETMINMAXINFO => {
            (*pointer).appearance.minimum(lparam);
            0
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            (*pointer).appearance.paint_chrome(hwnd);
            0
        }
        WM_DRAWITEM => (*pointer).draw_item(&*(lparam as *const DRAWITEMSTRUCT)),
        WM_MEASUREITEM => (*pointer).measure_item(&mut *(lparam as *mut MEASUREITEMSTRUCT)),
        WM_CHAT_COPIED => {
            (*pointer).status(if wparam == 1 {
                "已复制完整对话到剪贴板"
            } else {
                "已复制到剪贴板"
            });
            0
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            (*pointer).appearance.color(message, wparam, lparam)
        }
        WM_SETTINGCHANGE | WM_SYSCOLORCHANGE => {
            (*pointer).appearance.refresh_colors();
            crate::ui::chat_view::set_theme(
                (*pointer).control(crate::ui::layout::MESSAGES),
                (*pointer).appearance.palette,
                (*pointer).appearance.high_contrast,
            );
            InvalidateRect(hwnd, null(), 1);
            0
        }
        WM_CLOSE => {
            ShowWindow(hwnd, SW_HIDE);
            0
        }
        WM_DESTROY => {
            KillTimer(hwnd, 1);
            tray::remove(hwnd);
            PostQuitMessage(0);
            0
        }
        _ if tray::handle_message(hwnd, message, wparam, lparam) => 0,
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

#[cfg(test)]
mod install_tests {
    use super::*;

    unsafe extern "system" fn test_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        // These lifecycle branches do not read Window; never construct fake &mut Window.
        if matches!(msg, WM_CLOSE | WM_TIMER | WM_DESTROY) || msg == crate::install::EXIT_MESSAGE {
            procedure(hwnd, msg, wp, lp)
        } else {
            DefWindowProcW(hwnd, msg, wp, lp)
        }
    }

    #[test]
    fn install_native_exit_defers_reentrant_destroy_and_x_only_hides() {
        unsafe {
            let class = super::super::wide("miniQInstallDispatchTest");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(test_proc),
                lpszClassName: class.as_ptr(),
                ..std::mem::zeroed()
            };
            RegisterClassW(&wc);
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                class.as_ptr(),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                100,
                100,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null(),
            );
            assert!(!hwnd.is_null());
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 1);
            ShowWindow(hwnd, SW_SHOW);
            SendMessageW(hwnd, WM_CLOSE, 0, 0);
            assert_ne!(IsWindow(hwnd), 0);
            assert_eq!(IsWindowVisible(hwnd), 0);
            let guard = DispatchGuard::enter().unwrap();
            SendMessageW(hwnd, crate::install::EXIT_MESSAGE, 0, 0);
            SendMessageW(hwnd, WM_TIMER, 1, 0);
            assert_ne!(
                IsWindow(hwnd),
                0,
                "modal/reentrant dispatch must retain its owner"
            );
            drop(guard);
            SendMessageW(hwnd, WM_TIMER, 1, 0);
            assert_eq!(
                IsWindow(hwnd),
                0,
                "hidden window exits once dispatch unwinds"
            );
            crate::install::reset_test_exit();
            let mut message = std::mem::zeroed();
            PeekMessageW(
                &mut message,
                std::ptr::null_mut(),
                WM_QUIT,
                WM_QUIT,
                PM_REMOVE,
            );
        }
    }
}
