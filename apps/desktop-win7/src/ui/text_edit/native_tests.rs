use super::*;
use std::ptr::{null, null_mut};
use windows_sys::Win32::UI::Controls::EM_GETSEL;

pub(crate) unsafe fn assert_select_all(editor: HWND) {
    let length = GetWindowTextLengthW(editor) as u32;
    assert!(length > 0);
    SendMessageW(editor, EM_SETSEL, 0, 0);
    SendMessageW(editor, WM_CHAR, 1, 0);
    let (mut start, mut end) = (0u32, 0u32);
    SendMessageW(
        editor,
        EM_GETSEL,
        &mut start as *mut _ as usize,
        &mut end as *mut _ as isize,
    );
    assert_eq!((start, end), (0, length));
    assert_eq!(GetWindowTextLengthW(editor) as u32, length);
}

struct Editor(HWND);
impl Editor {
    unsafe fn new(style: u32) -> Self {
        let hwnd = CreateWindowExW(
            0,
            wide("EDIT").as_ptr(),
            wide("完整中文😀\r\nsecond line").as_ptr(),
            WS_POPUP | style,
            0,
            0,
            300,
            100,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        );
        assert!(!hwnd.is_null());
        assert!(install(hwnd));
        Self(hwnd)
    }
    unsafe fn selection(&self) -> (u32, u32) {
        let (mut start, mut end) = (0u32, 0u32);
        SendMessageW(
            self.0,
            EM_GETSEL,
            &mut start as *mut _ as usize,
            &mut end as *mut _ as isize,
        );
        (start, end)
    }
    unsafe fn text(&self) -> String {
        let mut buffer = vec![0u16; GetWindowTextLengthW(self.0) as usize + 1];
        let count = GetWindowTextW(self.0, buffer.as_mut_ptr(), buffer.len() as i32);
        String::from_utf16(&buffer[..count as usize]).unwrap()
    }
}
impl Drop for Editor {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.0);
        }
    }
}
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

#[test]
fn native_text_shortcuts_select_complete_unicode_and_undo_insertion() {
    unsafe {
        let editor = Editor::new(ES_MULTILINE as u32 | ES_WANTRETURN as u32);
        let original = editor.text();
        SendMessageW(editor.0, WM_CHAR, 1, 0);
        assert_eq!(
            editor.selection(),
            (0, original.encode_utf16().count() as u32)
        );
        // Verify undo independently of selection deletion: standard EDIT does
        // not promise that replacing a selection is one atomic undo operation.
        let end = original.encode_utf16().count();
        SendMessageW(editor.0, EM_SETSEL, end, end as isize);
        SendMessageW(editor.0, WM_CHAR, '改' as usize, 0);
        assert_eq!(editor.text(), format!("{original}改"));
        SendMessageW(editor.0, WM_CHAR, 26, 0);
        assert_eq!(editor.text(), original);
        SendMessageW(editor.0, EM_SETSEL, 0, 0);
        SendMessageW(editor.0, WM_CHAR, '字' as usize, 0);
        assert!(editor.text().starts_with('字'));
    }
}

#[test]
fn native_text_shortcuts_replacement_undo_matches_standard_edit() {
    unsafe {
        let editor = Editor::new(ES_MULTILINE as u32 | ES_WANTRETURN as u32);
        let reference = Editor::new(ES_MULTILINE as u32 | ES_WANTRETURN as u32);
        assert_ne!(RemoveWindowSubclass(reference.0, Some(procedure), 1), 0);

        SendMessageW(editor.0, WM_CHAR, 1, 0);
        SendMessageW(reference.0, EM_SETSEL, 0, -1);
        for hwnd in [editor.0, reference.0] {
            SendMessageW(hwnd, WM_CHAR, '改' as usize, 0);
        }
        assert_eq!(editor.text(), "改");
        assert_eq!(reference.text(), "改");

        SendMessageW(editor.0, WM_CHAR, 26, 0);
        SendMessageW(reference.0, WM_UNDO, 0, 0);
        assert_eq!(editor.text(), reference.text());
        assert_eq!(editor.selection(), reference.selection());
    }
}

// Observe the actual native command route without reading or overwriting the
// user's clipboard. Attachment tests separately exercise WM_PASTE interception.
unsafe extern "system" fn observe(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    data: usize,
) -> LRESULT {
    if matches!(message, WM_COPY | WM_CUT | WM_PASTE) {
        (*(data as *mut Vec<u32>)).push(message);
        return 0;
    }
    DefSubclassProc(hwnd, message, wp, lp)
}

#[test]
fn native_text_shortcuts_dispatch_each_clipboard_command_once() {
    unsafe {
        let editor = Editor::new(ES_MULTILINE as u32);
        let mut commands = Vec::<u32>::new();
        assert_ne!(
            SetWindowSubclass(editor.0, Some(observe), 2, &mut commands as *mut _ as usize),
            0
        );
        for character in [3, 24, 22] {
            SendMessageW(editor.0, WM_CHAR, character, 0);
        }
        assert_eq!(commands, [WM_COPY, WM_CUT, WM_PASTE]);
        RemoveWindowSubclass(editor.0, Some(observe), 2);
    }
}

#[test]
fn native_text_shortcuts_preserve_read_only_and_password_controls() {
    unsafe {
        let readonly = Editor::new(ES_MULTILINE as u32 | ES_READONLY as u32);
        let original = readonly.text();
        SendMessageW(readonly.0, WM_CHAR, 1, 0);
        assert_eq!(
            readonly.selection().1,
            original.encode_utf16().count() as u32
        );
        for character in [22, 24, 26] {
            SendMessageW(readonly.0, WM_CHAR, character, 0);
        }
        assert_eq!(readonly.text(), original);
        let password = Editor::new(ES_PASSWORD as u32 | ES_AUTOHSCROLL as u32);
        let original = password.text();
        SendMessageW(password.0, WM_CHAR, 1, 0);
        assert_eq!(
            password.selection().1,
            original.encode_utf16().count() as u32
        );
        // Native password EDIT rejects WM_COPY/WM_CUT without exporting secrets.
        SendMessageW(password.0, WM_CHAR, 24, 0);
        assert_eq!(password.text(), original);
    }
}
