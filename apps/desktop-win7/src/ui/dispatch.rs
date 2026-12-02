use super::{command, create_controls, layout, tray, Window};
use std::{cell::Cell, ptr::null};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    Graphics::Gdi::InvalidateRect,
    UI::WindowsAndMessaging::*,
};

thread_local! { static DISPATCHING_STATE: Cell<bool> = const { Cell::new(false) }; }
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
            | WM_CTLCOLORSTATIC
            | WM_CTLCOLOREDIT
            | WM_CTLCOLORLISTBOX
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
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    if pointer.is_null() {
        return DefWindowProcW(hwnd, message, wparam, lparam);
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
        WM_ERASEBKGND => (*pointer).appearance.erase(wparam, hwnd),
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            (*pointer).appearance.color(message, wparam, lparam)
        }
        WM_SETTINGCHANGE | WM_SYSCOLORCHANGE => {
            (*pointer).appearance.refresh_colors();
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
