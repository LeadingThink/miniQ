use super::{appearance::read_control, Window};
use crate::{
    controller::{Command, RequestKind},
    ui::layout::*,
};
use windows_sys::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};

pub(super) fn command(hwnd: HWND, state: &mut Window, wparam: usize) {
    let id = wparam & 0xffff;
    let code = (wparam >> 16) as u32;
    match id {
        SESSIONS if code == LBN_SELCHANGE && state.requests.can_navigate() => {
            let index = unsafe { SendMessageW(state.control(SESSIONS), LB_GETCURSEL, 0, 0) };
            if index >= 0 {
                if let Some(session) = state.model.sessions.get(index as usize) {
                    state.open(session.id.clone());
                }
            }
        }
        EDITOR if code == EN_SETFOCUS || code == EN_KILLFOCUS => {
            // SAFETY: hwnd is the live main window dispatching this WM_COMMAND.
            unsafe {
                state
                    .appearance
                    .set_editor_focused(hwnd, code == EN_SETFOCUS);
            }
        }
        THEME_TOGGLE => state.toggle_theme(hwnd),
        SETTINGS => state.show_settings(hwnd),
        SKILLS => state.show_skills(hwnd),
        SEARCH => state.show_search(hwnd),
        INTERACTIONS => state.show_interactions(hwnd),
        APPROVAL_MODE if code == BN_CLICKED as u32 && state.can_change_approval() => {
            state.choose_approval_mode(hwnd);
        }
        RENAME | DELETE => state.manage_dialog(hwnd, id == DELETE),
        SEND if state.sessions.pending.is_none()
            && !state.requests.approval_update
            && !state.sending
            && !state.loading
            && !state.requests.disconnected =>
        {
            send(hwnd, state)
        }
        STOP if can_stop(
            state.sending,
            &state.interactions.status,
            state.requests.cancel.is_some(),
            state.requests.disconnected,
            state.model.active_session.is_some(),
        ) =>
        {
            let session_id = state.model.active_session.clone().unwrap();
            let request = state.requests.begin(RequestKind::Cancel);
            state.status("正在终止当前对话…");
            state.command(Command::Cancel {
                request,
                session_id,
            });
        }
        REFRESH => {
            state.settings_snapshot.refresh();
            state.refresh_sessions();
        }
        OLDER
            if !state.loading && state.requests.older.is_none() && !state.requests.disconnected =>
        {
            if let (Some(session_id), Some(before)) =
                (state.model.active_session.clone(), state.cursor.clone())
            {
                let request = state.requests.begin(RequestKind::Older);
                state.command(Command::Older {
                    request,
                    session_id,
                    before,
                });
            }
        }
        NEW if state.requests.can_navigate() => match crate::preview::choose_directory(hwnd) {
            Ok(Some(path)) => state.command(Command::Create(path.to_string_lossy().into_owned())),
            Err(error) => state.status(&error),
            _ => {}
        },
        PREVIEW => {
            state.show_attachments(hwnd);
        }
        _ => {}
    }
}

fn send(hwnd: HWND, state: &mut Window) {
    if state
        .model
        .active_session
        .as_deref()
        .is_some_and(|session| state.attachments.pending.busy(session))
    {
        state.status("附件仍在准备中，请完成后再发送；输入和草稿已保留");
        return;
    }
    state.settings_snapshot.poll();
    if !state.settings_snapshot.ready() {
        state.status("请先在“模型设置”中配置 API 地址和模型，再发送消息");
        state.show_settings(hwnd);
        return;
    }
    let text = read_control(state.control(EDITOR));
    let Some(session_id) = state.model.active_session.clone() else {
        state.status("请先新建或选择会话");
        return;
    };
    let (attachment_ids, attachments) = state.attachments.drafts.snapshot(&session_id);
    if text.trim().is_empty() && attachments.is_empty() {
        return;
    }
    state.sending = true;
    state.interactions.begin_send();
    let request = state.requests.begin(RequestKind::Send);
    state
        .attachments
        .drafts
        .submitted(&session_id, &attachment_ids);
    state.command(Command::Send {
        request,
        session_id,
        text,
        attachments,
        attachment_ids,
    });
}
