use super::{read_control, wide, Window};
use crate::ui::layout::*;
use crate::{
    controller::Command,
    rpc::SessionSummary,
    sessions::{can_delete, Change, Operation},
};
use serde_json::Value;
use windows_sys::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};

impl Window {
    pub(super) fn session_display_title(&self, index: usize) -> std::borrow::Cow<'_, str> {
        let row = self.model.sessions.get(index);
        let title = row
            .and_then(|row| row.title.as_deref())
            .unwrap_or("未命名会话");
        if let Some(label) = row.and_then(|row| self.sessions.attention_label(&row.id)) {
            format!("[{label}] {title}").into()
        } else {
            title.into()
        }
    }

    pub(super) fn save_draft(&mut self) {
        if let Some(id) = &self.model.active_session {
            if self.sessions.alive(id) {
                self.sessions
                    .drafts
                    .insert(id.clone(), read_control(self.control(EDITOR)));
            }
        }
    }
    pub(super) fn can_manage(&self, delete: bool) -> bool {
        let Some(id) = self.model.active_session.as_deref() else {
            return false;
        };
        !self.requests.disconnected
            && !self.loading
            && self.sessions.alive(id)
            && self.sessions.pending.is_none()
            && self.requests.send.is_none()
            && !self.sending
            && !self.attachments.pending.busy(id)
            && (!delete
                || can_delete(
                    &self.interactions,
                    self.sending,
                    self.attachments.pending.busy(id),
                ))
    }
    pub(super) fn manage_dialog(&mut self, hwnd: HWND, delete: bool) {
        if !self.can_manage(delete) {
            self.status("请等待发送回执、附件准备、任务及审批/问题/队列完成后再操作");
            return;
        }
        // Capture identity before the nested loop. The enclosing DispatchGuard
        // remains held, so owner notifications cannot borrow Window again.
        let id = self.model.active_session.clone().unwrap();
        let title = self
            .model
            .sessions
            .iter()
            .find(|s| s.id == id)
            .and_then(|s| s.title.as_deref())
            .unwrap_or("未命名会话")
            .to_owned();
        let change = if delete {
            if !(self.dialogs.confirm)(hwnd, &title) {
                return;
            }
            Change::Delete
        } else {
            match (self.dialogs.rename)(hwnd, &title) {
                Ok(Some(title)) => Change::Rename(title),
                Ok(None) => return,
                Err(error) => {
                    self.status(&error);
                    return;
                }
            }
        };
        match self.sessions.begin(id, change) {
            Ok(operation) => self.command(Command::Manage(operation)),
            Err(error) => self.status(&error),
        }
    }
    pub(super) fn refresh_sessions(&mut self) {
        let generation = self.sessions.refresh();
        self.command(Command::Refresh(generation));
    }
    pub(super) fn receive_sessions(&mut self, generation: u64, sessions: Vec<SessionSummary>) {
        let Some(sessions) = self.sessions.list(generation, sessions) else {
            return;
        };
        self.model.sessions = sessions;
        self.render_sessions();
        self.open_available();
    }
    fn open_available(&mut self) {
        if self.model.active_session.is_none() {
            if let Some(session) = self.model.sessions.first() {
                self.open(session.id.clone());
            } else {
                self.status("没有会话：点击新建，选择一个项目目录");
            }
        }
    }
    fn render_sessions(&self) {
        unsafe {
            SendMessageW(self.control(SESSIONS), LB_RESETCONTENT, 0, 0);
            for (index, session) in self.model.sessions.iter().enumerate() {
                let title = wide(session.title.as_deref().unwrap_or("未命名会话"));
                SendMessageW(
                    self.control(SESSIONS),
                    LB_ADDSTRING,
                    0,
                    title.as_ptr() as isize,
                );
                if self.model.active_session.as_deref() == Some(&session.id) {
                    SendMessageW(self.control(SESSIONS), LB_SETCURSEL, index, 0);
                }
            }
        }
    }
    pub(super) fn managed(&mut self, operation: Operation, result: Result<(), String>) {
        if !self.sessions.finish(&operation) {
            return;
        }
        let observed = self.sessions.observed(&operation);
        match result {
            Err(error) => {
                self.sessions
                    .errors
                    .insert(operation.session_id.clone(), error);
                if self.model.active_session.as_deref() == Some(&operation.session_id) {
                    if self.loading {
                        self.status("正在读取会话…");
                    } else {
                        self.status(&self.interactions.summary());
                    }
                }
            }
            Ok(()) => match operation.change {
                Change::Rename(title) => {
                    if observed {
                        return;
                    }
                    self.sessions
                        .renamed(&operation.session_id, title, &mut self.model.sessions);
                    self.render_sessions();
                }
                Change::Delete => self.deleted(&operation.session_id),
            },
        }
    }
    pub(super) fn metadata_event(&mut self, event: &Value) -> bool {
        match event["type"].as_str() {
            Some("session_deleted") => {
                if let Some(id) = event["sessionId"].as_str() {
                    self.deleted(id);
                }
                true
            }
            Some("session_renamed") => {
                if let (Some(id), Some(title)) =
                    (event["sessionId"].as_str(), event["title"].as_str())
                {
                    self.sessions
                        .renamed(id, title.to_owned(), &mut self.model.sessions);
                    self.render_sessions();
                }
                true
            }
            _ => false,
        }
    }
    fn deleted(&mut self, id: &str) {
        self.sessions.delete(id, &mut self.model.sessions);
        self.attachments.discard_session(id);
        if self.requests.deferred_open.as_deref() == Some(id) {
            self.requests.deferred_open = None;
        }
        if self.model.active_session.as_deref() == Some(id) {
            self.requests.generation += 1;
            self.requests.open = None;
            self.requests.older = None;
            self.requests.send = None;
            self.interactions.reset(self.requests.generation);
            self.model.active_session = None;
            self.model.working_directory = None;
            self.model.messages.clear();
            self.model.preview = None;
            self.pending_events.clear();
            self.cursor = None;
            self.loading = false;
            self.sending = false;
            self.last_sequence = 0;
            self.clear_stream();
            self.settings_snapshot.open(None);
            if let Ok(mut session) = self.attachments.session.lock() {
                *session = None;
            }
            unsafe {
                SetWindowTextW(self.control(EDITOR), wide("").as_ptr());
            }
            self.render();
        }
        self.render_sessions();
        self.update_attachments();
        self.open_available();
        self.refresh_sessions();
    }
}
