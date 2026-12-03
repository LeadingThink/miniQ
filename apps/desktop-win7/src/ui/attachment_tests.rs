use super::*;
use crate::attachments::Attachment;
use std::ptr::{null, null_mut};

fn injected(_: HWND) -> Result<Option<Snapshot>, String> {
    Ok(Some(Snapshot::Files(
        crate::attachments::formats::hdrop_bytes(&["C:/中文.txt".into(), "C:/second.txt".into()])?,
    )))
}
fn text_only(_: HWND) -> Result<Option<Snapshot>, String> {
    Ok(None)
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
        for (message, key) in [(WM_PASTE, 0), (WM_CHAR, 22)] {
            SendMessageW(editor, message, key, 0);
            *host.session.lock().unwrap() = Some("other".into());
            assert!(host.pending.busy("original"));
            let (session, result, ticket) = host.paste_receive.try_recv().unwrap();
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
        // Exercise real button dispatch through the owned native window.
        window.test_select_and_command(4);
        assert!(
            matches!(receiver.try_recv().unwrap(), Action::Preview(s, a) if s == "a" && a == attachment)
        );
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
