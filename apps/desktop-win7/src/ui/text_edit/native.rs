use super::{command, Command};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::{
        Controls::{GetComboBoxInfo, COMBOBOXINFO, EM_SETSEL},
        Input::KeyboardAndMouse::{GetKeyState, VK_MENU},
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

pub(crate) unsafe fn install(editor: HWND) -> bool {
    SetWindowSubclass(editor, Some(procedure), 1, 0) != 0
}

pub(crate) unsafe fn install_combo(combo: HWND) -> bool {
    let mut info = COMBOBOXINFO {
        cbSize: std::mem::size_of::<COMBOBOXINFO>() as u32,
        ..Default::default()
    };
    GetComboBoxInfo(combo, &mut info) != 0 && !info.hwndItem.is_null() && install(info.hwndItem)
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    if message == WM_NCDESTROY {
        RemoveWindowSubclass(hwnd, Some(procedure), id);
    } else if message == WM_CHAR {
        // TranslateMessage emits control characters for Ctrl+A/C/X/V/Z.
        // Handling WM_CHAR once avoids executing both keydown and char events.
        // AltGr (Ctrl+Alt) must remain available for keyboard-layout input.
        let alt = GetKeyState(VK_MENU as i32) < 0;
        let read_only = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & ES_READONLY as u32 != 0;
        if let Some(command) = command(wp, alt, read_only) {
            let message = match command {
                Command::SelectAll => {
                    SendMessageW(hwnd, EM_SETSEL, 0, -1);
                    return 0;
                }
                Command::Copy => WM_COPY,
                Command::Cut => WM_CUT,
                Command::Paste => WM_PASTE,
                Command::Undo => WM_UNDO,
                Command::Ignore => return 0,
            };
            // Re-enter the subclass chain so the chat attachment handler sees
            // exactly the same WM_PASTE as a native context-menu paste.
            SendMessageW(hwnd, message, 0, 0);
            return 0;
        }
    }
    DefSubclassProc(hwnd, message, wp, lp)
}

#[cfg(test)]
#[path = "native_tests.rs"]
pub(super) mod tests;
