use super::*;
use crate::ui::{layout, paint, theme::ThemeMode};
use windows_sys::Win32::{
    Foundation::RECT,
    Graphics::Gdi::{GetDC, ReleaseDC, DT_SINGLELINE},
};

#[test]
fn sidebar_native_background_approval_marks_only_the_owner_without_navigation() {
    let mut f = fixture();
    let generation = f.state.sessions.refresh();
    let rows = f.state.model.sessions.clone();
    f.state.receive_sessions(generation, rows);
    let list = f.state.control(SESSIONS);
    let editor = f.state.control(EDITOR);
    unsafe { SetWindowTextW(editor, wide("当前草稿").as_ptr()) };
    f.state.event(json!({
        "type":"approval_requested", "sessionId":"b", "approval":{"id":"p"},
    }));
    assert_eq!(f.state.session_display_title(0), "A");
    assert_eq!(f.state.session_display_title(1), "[待审批] B");
    assert_eq!(unsafe { SendMessageW(list, LB_GETCURSEL, 0, 0) }, 0);
    assert_eq!(read_control(editor), "当前草稿");
    assert_eq!(f.state.model.active_session.as_deref(), Some("a"));
    assert!(f.state.interactions.pending.is_empty());
    assert!(f.state.sessions.background_approval_notice(Some("a")));
    f.state.event(json!({
        "type":"approval_resolved", "sessionId":"b", "approval":{"id":"p"},
    }));
    assert_eq!(f.state.session_display_title(1), "B");
}

#[test]
fn sidebar_native_rows_keep_spacing_after_guarded_creation_refresh_and_theme_toggle() {
    let mut f = fixture();
    let list = f.state.control(SESSIONS);
    let dpi = f.state.appearance.dpi;
    let title = format!(
        "{}完整标题末尾🦀",
        "分析文件夹中的文件类型与数量".repeat(30)
    );
    f.state.model.sessions = serde_json::from_value(json!([
        {"id":"a","title":title}, {"id":"b","title":"第二个会话"}, {"id":"c","title":"第三个会话"}
    ]))
    .unwrap();
    for mode in [ThemeMode::Light, ThemeMode::Dark, ThemeMode::Light] {
        if f.state.appearance.mode != mode {
            unsafe {
                SendMessageW(f.state.control(THEME_TOGGLE), BM_CLICK, 0, 0);
            }
        }
        assert_eq!(f.state.appearance.mode, mode);
        let generation = f.state.sessions.list_generation;
        let sessions = f.state.model.sessions.clone();
        f.state.receive_sessions(generation, sessions);
        unsafe {
            let row_height = SendMessageW(list, LB_GETITEMHEIGHT, 0, 0) as i32;
            assert_eq!(row_height, layout::scale(layout::SESSION_ROW_HEIGHT, dpi));
            let mut first: RECT = std::mem::zeroed();
            let mut second: RECT = std::mem::zeroed();
            assert_ne!(
                SendMessageW(list, LB_GETITEMRECT, 0, (&mut first as *mut RECT) as isize),
                LB_ERR as isize
            );
            assert_ne!(
                SendMessageW(list, LB_GETITEMRECT, 1, (&mut second as *mut RECT) as isize),
                LB_ERR as isize
            );
            assert_eq!(first.bottom - first.top, row_height);
            assert_eq!(second.top - first.top, row_height);
            let dc = GetDC(list);
            assert!(!dc.is_null());
            let font_height = paint::line_height(dc, f.state.appearance.fonts.body_bold);
            ReleaseDC(list, dc);
            assert!(row_height >= font_height + layout::scale(16, dpi));
            // Ellipsis is only a painting choice: keep the complete stored title.
            let length = SendMessageW(list, LB_GETTEXTLEN, 0, 0) as usize;
            let mut stored = vec![0u16; length + 1];
            SendMessageW(list, LB_GETTEXT, 0, stored.as_mut_ptr() as isize);
            assert_eq!(String::from_utf16(&stored[..length]).unwrap(), title);
            SendMessageW(list, LB_SETCURSEL, 1, 0);
            assert_eq!(SendMessageW(list, LB_GETCURSEL, 0, 0), 1);
        }
    }
}

#[test]
fn sidebar_native_toolbar_labels_fit_both_themes_without_overlapping() {
    let f = fixture();
    let dpi = f.state.appearance.dpi;
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        if f.state.appearance.mode != mode {
            unsafe {
                SendMessageW(f.state.control(THEME_TOGGLE), BM_CLICK, 0, 0);
            }
        }
        assert_eq!(
            read_control(f.state.control(THEME_TOGGLE)),
            mode.toggle_label()
        );
        for id in [THEME_TOGGLE, REFRESH, RENAME, DELETE] {
            unsafe {
                let control = f.state.control(id);
                let mut rect: RECT = std::mem::zeroed();
                GetClientRect(control, &mut rect);
                let dc = GetDC(control);
                assert!(!dc.is_null());
                let (width, height) = paint::measure_text(
                    dc,
                    &read_control(control),
                    rect.right,
                    f.state.appearance.fonts.small_bold,
                    DT_SINGLELINE,
                );
                ReleaseDC(control, dc);
                // Owner-draw buttons reserve 10px each side, a 14px icon and 6px gap.
                assert!(
                    rect.right >= width + layout::scale(40, dpi),
                    "button {id} cuts off its label"
                );
                assert!(rect.bottom >= height + layout::scale(8, dpi));
            }
        }
    }
}
