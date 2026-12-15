use super::*;
use crate::attachments::Attachment;
use std::ptr::{null, null_mut};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardState, SetKeyboardState};

// SetKeyboardState changes only this test thread's translation state; it does
// not send global input. Restore even if a native assertion fails.
struct KeyboardState([u8; 256]);
impl KeyboardState {
    unsafe fn shift() -> Self {
        let mut saved = Self([0; 256]);
        assert_ne!(GetKeyboardState(saved.0.as_mut_ptr()), 0);
        let mut shifted = saved.0;
        shifted[VK_SHIFT as usize] = 0x80;
        shifted[VK_MENU as usize] = 0;
        assert_ne!(SetKeyboardState(shifted.as_ptr()), 0);
        saved
    }
}
impl Drop for KeyboardState {
    fn drop(&mut self) {
        unsafe {
            SetKeyboardState(self.0.as_ptr());
        }
    }
}

fn injected(_: HWND) -> Result<Option<Snapshot>, String> {
    Ok(Some(Snapshot::Files(
        crate::attachments::formats::hdrop_bytes(&["C:/中文.txt".into(), "C:/second.txt".into()])?,
    )))
}
fn text_only(_: HWND) -> Result<Option<Snapshot>, String> {
    Ok(None)
}
fn injected_image(_: HWND) -> Result<Option<Snapshot>, String> {
    Ok(Some(Snapshot::Images(vec![(vec![1, 2, 3], false)])))
}
fn invalid(_: HWND) -> Result<Option<Snapshot>, String> {
    Err("invalid clipboard".into())
}
#[test]
fn attachment_picker_is_owned_modal_and_rejects_ownerless_invocation() {
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    let owner = 42usize as HWND;
    let mut buffer = [0u16; 32];
    let dialog = file_dialog(owner, &mut buffer);
    assert_eq!(dialog.hwndOwner, owner);
    assert_eq!(dialog.lpstrFile, buffer.as_mut_ptr());
    assert_ne!(dialog.Flags & OFN_ALLOWMULTISELECT, 0);
    assert_ne!(dialog.Flags & OFN_NOCHANGEDIR, 0);
    assert!(choose_files(null_mut()).is_err());
}

#[test]
fn attachment_native_edit_paste_message_and_shortcut_injection_is_session_scoped() {
    const MENU_PASTE: usize = EDIT_MENU_FIRST + 3;
    unsafe {
        let host = Host::default();
        *host.session.lock().unwrap() = Some("original".into());
        let editor = CreateWindowExW(
            0,
            super::super::wide("EDIT").as_ptr(),
            null(),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            200,
            80,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        );
        assert!(!editor.is_null());
        assert!(crate::ui::text_edit::install(editor));
        let target = Box::into_raw(Box::new(PasteTarget {
            sender: host.pasted.clone(),
            session: host.session.clone(),
            capture: injected,
            pending: host.pending.clone(),
        }));
        assert_ne!(
            SetWindowSubclass(editor, Some(editor_proc), 1, target as usize),
            0
        );
        let _keyboard = KeyboardState::shift();
        for (message, key) in [
            (WM_PASTE, 0),
            (WM_CHAR, 22),
            (WM_KEYDOWN, VK_INSERT as usize),
            (WM_COMMAND, MENU_PASTE),
        ] {
            SendMessageW(editor, message, key, 0);
            *host.session.lock().unwrap() = Some("other".into());
            assert!(host.pending.busy("original"));
            let (session, result, ticket) = host.paste_receive.try_recv().unwrap();
            assert!(
                host.paste_receive.try_recv().is_err(),
                "paste must run once"
            );
            drop(ticket);
            assert!(!host.pending.busy("original"));
            assert_eq!(session.as_deref(), Some("original"));
            match result.unwrap() {
                Snapshot::Files(bytes) => assert_eq!(
                    crate::attachments::formats::hdrop_wide(&bytes)
                        .unwrap()
                        .len(),
                    2
                ),
                _ => panic!("expected files"),
            }
            *host.session.lock().unwrap() = Some("original".into());
        }
        (*target).capture = injected_image;
        SendMessageW(editor, WM_COMMAND, MENU_PASTE, 0);
        let (session, result, ticket) = host.paste_receive.try_recv().unwrap();
        assert_eq!(session.as_deref(), Some("original"));
        assert!(matches!(result.unwrap(), Snapshot::Images(items) if items.len() == 1));
        drop(ticket);
        assert!(host.paste_receive.try_recv().is_err());

        use windows_sys::Win32::UI::Controls::EM_SETREADONLY;
        assert_ne!(SendMessageW(editor, EM_SETREADONLY, 1, 0), 0);
        SendMessageW(editor, WM_COMMAND, MENU_PASTE, 0);
        assert!(host.paste_receive.try_recv().is_err());
        assert_ne!(SendMessageW(editor, EM_SETREADONLY, 0, 0), 0);

        (*target).capture = invalid;
        SendMessageW(editor, WM_PASTE, 0, 0);
        assert!(host.paste_receive.try_recv().unwrap().1.is_err());
        (*target).capture = text_only;
        // Ordinary typing remains native; no system clipboard access is performed.
        SendMessageW(editor, WM_CHAR, '字' as usize, 0);
        assert_eq!(super::super::appearance::read_control(editor), "字");
        assert!(host.paste_receive.try_recv().is_err());
        DestroyWindow(editor); // Subclass RAII frees PasteTarget exactly once.
    }
}

#[test]
fn attachment_history_queue_rows_and_copy_preview_actions() {
    use super::super::attachments::*;
    let attachment = Attachment {
        path: "C:/中文.png".into(),
        name: "中文.png".into(),
        mime_type: Some("image/png".into()),
    };
    for label in ["历史", "排队", "草稿"] {
        let (sender, receiver) = mpsc::channel();
        let mut window = AttachmentWindow::show(null_mut(), sender).unwrap();
        window.update(
            Some("a".into()),
            vec![Row {
                label: label.into(),
                attachment: attachment.clone(),
                draft: None,
            }],
        );
        window.test_click(4);
        assert!(
            matches!(receiver.try_recv().unwrap(), Action::Preview(s, a) if s == "a" && a == attachment)
        );
        for id in [3, 5, 6] {
            window.test_click(id);
            assert!(receiver.try_recv().is_err());
        }
        window.test_select_and_command(5);
        assert!(
            matches!(receiver.try_recv().unwrap(), Action::Copy(s, a, false, _) if s == "a" && a == attachment)
        );
        window.test_select_and_command(6);
        assert!(
            matches!(receiver.try_recv().unwrap(), Action::Copy(s, a, true, _) if s == "a" && a == attachment)
        );
    }
}

#[test]
fn attachment_native_preview_requires_selection_for_multiple_rows() {
    use super::super::attachments::*;

    let (sender, receiver) = mpsc::channel();
    let mut window = AttachmentWindow::show(null_mut(), sender).unwrap();
    window.update(Some("a".into()), vec![]);
    window.test_click(4);
    assert!(receiver.try_recv().is_err());

    let rows = ["first.png", "second.png"].map(|name| Row {
        label: name.into(),
        attachment: Attachment {
            path: format!("C:/{name}"),
            name: name.into(),
            mime_type: Some("image/png".into()),
        },
        draft: None,
    });
    window.update(Some("a".into()), rows.to_vec());
    window.test_click(4);
    assert!(receiver.try_recv().is_err());

    window.test_select(1);
    window.test_click(4);
    assert!(matches!(receiver.try_recv().unwrap(), Action::Preview(s, a)
        if s == "a" && a == rows[1].attachment));
}

#[test]
fn attachment_native_window_erases_exposed_regions_while_moving() {
    use super::super::attachments::*;
    use windows_sys::Win32::Graphics::Gdi::{GetSysColorBrush, COLOR_WINDOW};

    let (sender, _receiver) = mpsc::channel();
    let window = AttachmentWindow::show(null_mut(), sender).unwrap();
    unsafe {
        let hwnd = window.hwnd();
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        assert_ne!(style & WS_CLIPCHILDREN, 0);

        let class = super::super::wide("miniQ.Win7.Attachments");
        let mut info = WNDCLASSW::default();
        let instance = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(null());
        assert_ne!(GetClassInfoW(instance, class.as_ptr(), &mut info), 0);
        assert_ne!(info.style & CS_HREDRAW, 0);
        assert_ne!(info.style & CS_VREDRAW, 0);
        assert_eq!(info.hbrBackground, GetSysColorBrush(COLOR_WINDOW));
    }
}

#[test]
fn attachment_paste_status_clears_only_after_last_matching_job() {
    // The final job may come from the file picker rather than the original paste.
    assert!(should_restore_paste_status(
        Some("a"),
        "a",
        false,
        PASTE_STATUS
    ));
    assert!(!should_restore_paste_status(
        Some("a"),
        "a",
        true,
        PASTE_STATUS
    ));
    assert!(!should_restore_paste_status(
        Some("b"),
        "a",
        false,
        PASTE_STATUS
    ));
    assert!(!should_restore_paste_status(
        Some("a"),
        "a",
        false,
        "复制文件失败"
    ));
}

#[test]
fn attachment_preview_uses_only_a_live_visible_attachment_owner() {
    unsafe {
        let main = CreateWindowExW(
            0,
            super::super::wide("STATIC").as_ptr(),
            null(),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            200,
            100,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        );
        let attachment = CreateWindowExW(
            0,
            super::super::wide("STATIC").as_ptr(),
            null(),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            200,
            100,
            main,
            null_mut(),
            null_mut(),
            null(),
        );
        assert!(!main.is_null());
        assert!(!attachment.is_null());

        ShowWindow(attachment, SW_SHOW);
        assert_eq!(preview_owner(main, Some(attachment)), attachment);
        ShowWindow(attachment, SW_HIDE);
        assert_eq!(preview_owner(main, Some(attachment)), main);
        DestroyWindow(attachment);
        assert_eq!(preview_owner(main, Some(attachment)), main);
        DestroyWindow(main);
    }
}
