use crate::{
    chat::ChatViewModel,
    controller::{Bridge, Command, Notice},
    interaction::SessionInteraction,
    rpc::RpcClient,
    tray,
};
use serde_json::Value;
use std::sync::mpsc::TryRecvError;
use tokio::runtime::Handle;
use windows_sys::Win32::{
    Foundation::HWND, Graphics::Gdi::InvalidateRect, UI::WindowsAndMessaging::*,
};

#[path = "appearance.rs"]
mod appearance;
#[path = "attachment_host.rs"]
mod attachment_host;
#[path = "chrome.rs"]
mod chrome;
#[path = "dispatch.rs"]
mod dispatch;
#[path = "interaction_host.rs"]
mod interaction_host;
#[path = "model_status.rs"]
mod model_status;
#[path = "requests.rs"]
mod requests;
#[path = "search_host.rs"]
mod search_host;
#[path = "session_dialog.rs"]
mod session_dialog;
#[path = "session_host.rs"]
mod session_host;
#[path = "skill_host.rs"]
mod skill_host;
#[path = "transcript.rs"]
mod transcript;
use super::attachments;
use super::layout::*;
use appearance::{create_controls, layout, read_control, Appearance};
use dispatch::procedure;
use model_status::SettingsSnapshot;
use requests::Requests;
#[path = "commands.rs"]
mod commands;
use commands::command;

struct Window {
    client: RpcClient,
    runtime: Handle,
    appearance: Appearance,
    settings_snapshot: SettingsSnapshot,
    bridge: Bridge,
    model: ChatViewModel,
    controls: Vec<(usize, HWND)>,
    streaming: String,
    cursor: Option<Value>,
    sending: bool,
    pending_events: Vec<Value>,
    loading: bool,
    last_sequence: u64,
    requests: Requests,
    interactions: SessionInteraction,
    interaction_window: Option<super::interaction::InteractionWindow>,
    skill_window: Option<super::skills::SkillWindow>,
    search_window: Option<super::search::SearchWindow>,
    attachments: attachment_host::Host,
    sessions: crate::sessions::Sessions,
    dialogs: session_dialog::Dialogs,
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

impl Window {
    fn route_auxiliary(&self, message: &MSG) -> bool {
        self.interaction_window
            .as_ref()
            .is_some_and(|window| window.route(message))
            || self
                .skill_window
                .as_ref()
                .is_some_and(|window| window.route(message))
            || self.attachments.route(message)
            || self
                .search_window
                .as_ref()
                .is_some_and(|window| window.route(message))
            || unsafe { super::settings::route(message) }
    }
    fn poll(&mut self, hwnd: HWND) {
        self.drain();
        if self
            .sessions
            .background_approval_notice(self.model.active_session.as_deref())
        {
            tray::notify_approval(hwnd);
        }
        self.poll_interactions(hwnd);
        self.poll_attachments(hwnd);
        self.poll_skills();
        self.poll_search(hwnd);
        self.settings_snapshot.poll();
        unsafe {
            crate::ui::chat_view::tick(self.control(MESSAGES));
        }
        self.sync_controls();
        if !self.requests.disconnected && self.settings_snapshot.should_prompt() {
            self.show_settings(hwnd);
        }
    }
    fn command(&mut self, command: Command) {
        if self.requests.disconnected {
            self.status("后台连接已断开，请重启应用");
            return;
        }
        if self.bridge.commands.send(command).is_err() {
            self.disconnect();
        }
    }
    fn disconnect(&mut self) {
        self.requests.disconnected = true;
        self.requests.open = None;
        self.requests.older = None;
        self.requests.send = None;
        self.requests.cancel = None;
        self.loading = false;
        self.sending = false;
        self.pending_events.clear();
        self.clear_stream();
        self.sync_controls();
        self.render();
        self.status("后台连接已断开，请重启应用");
    }
    fn clear_stream(&mut self) {
        self.streaming.clear();
        self.requests.stream_id = None;
    }
    fn open(&mut self, id: String) {
        if !self.sessions.alive(&id) {
            return;
        }
        if self.requests.disconnected {
            self.status("后台连接已断开，请重启应用");
            return;
        }
        // Snapshot refreshes must wait for the send receipt as well as user
        // navigation. Do not advance its generation or discard its request.
        if !self.requests.allow_open(&id) {
            return;
        }
        self.save_draft();
        self.requests.generation += 1;
        self.interactions.reset(self.requests.generation);
        self.requests.older = None;
        self.model.active_session = Some(id.clone());
        self.refresh_approval_mode();
        self.model.working_directory = None;
        unsafe {
            let draft = self.sessions.drafts.get(&id).cloned().unwrap_or_default();
            SetWindowTextW(self.control(EDITOR), wide(&draft).as_ptr());
        }
        if let Ok(mut session) = self.attachments.session.lock() {
            *session = Some(id.clone());
        }
        self.settings_snapshot.open(Some(id.clone()));
        self.model.messages.clear();
        self.update_attachments();
        self.clear_stream();
        self.last_sequence = 0;
        self.cursor = None;
        self.loading = true;
        self.pending_events.clear();
        self.status("正在读取会话…");
        self.render_with_scroll(true);
        let request = self.requests.begin(crate::controller::RequestKind::Open);
        self.command(Command::Open {
            request,
            session_id: id,
        });
        self.sync_controls();
    }
    fn event(&mut self, event: Value) {
        if self.requests.disconnected {
            return;
        }
        if self.settings_snapshot.event(&event) {
            return;
        }
        if self.metadata_event(&event) {
            return;
        }
        if event["type"] == "session_approval_changed" {
            if event["sessionId"]
                .as_str()
                .is_some_and(|id| self.model.active_session.as_deref() == Some(id))
            {
                self.refresh_approval_mode();
            }
            return;
        }
        if event["type"] == "remote_resync" {
            self.settings_snapshot.refresh();
            if let Some(id) = self.model.active_session.clone() {
                self.open(id);
            }
            self.refresh_sessions();
            return;
        }
        if self.sessions.attention_event(&event) {
            unsafe { InvalidateRect(self.control(SESSIONS), std::ptr::null(), 0) };
        }
        if event["sessionId"].as_str() != self.model.active_session.as_deref() {
            return;
        }
        if self.loading {
            self.pending_events.push(event);
            return;
        }
        self.active_event(event);
    }

    fn active_event(&mut self, event: Value) {
        let sequence = event["eventCursor"]["sequence"].as_u64().unwrap_or(0);
        if sequence != 0 && sequence <= self.last_sequence {
            return;
        }
        self.last_sequence = sequence;
        if self.interactions.event(&event) {
            self.status(&self.interactions.summary());
            self.render();
        }
        match event["type"].as_str().unwrap_or("") {
            "assistant_delta" | "assistant_replaced" => {
                let Some(id) = event["messageId"].as_str() else {
                    return;
                };
                if self
                    .requests
                    .stream_id
                    .as_deref()
                    .is_some_and(|old| old != id)
                {
                    self.clear_stream();
                }
                self.requests.stream_id = Some(id.to_owned());
                if event["type"] == "assistant_replaced" {
                    if let Some(text) = event["text"].as_str() {
                        self.streaming = text.to_owned();
                    }
                } else if let Some(delta) = event["delta"].as_str() {
                    self.streaming.push_str(delta);
                }
            }
            "message_created" => {
                let message = event["message"].clone();
                if message["role"] == "assistant"
                    && self.requests.stream_id.is_some()
                    && message["id"].as_str() == self.requests.stream_id.as_deref()
                {
                    self.clear_stream();
                }
                if !self
                    .model
                    .messages
                    .iter()
                    .any(|old| old["id"] == message["id"])
                {
                    self.model.messages.push(message);
                }
            }
            "turn_completed" => {
                self.clear_stream();
                self.status(&self.interactions.summary());
            }
            "turn_failed" => {
                self.clear_stream();
                self.status(&self.interactions.summary());
            }
            "session_restored" | "session_rewritten" => {
                if let Some(id) = self.model.active_session.clone() {
                    self.open(id);
                }
                return;
            }
            "approval_requested"
            | "question_requested"
            | "approval_resolved"
            | "question_resolved"
            | "queue_changed"
            | "session_status_changed" => self.status(&self.interactions.summary()),
            _ => return,
        }
        self.render();
    }
    fn drain(&mut self) {
        loop {
            let notice = match self.bridge.notices.try_recv() {
                Ok(notice) => notice,
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.disconnect();
                    break;
                }
            };
            if self.requests.disconnected {
                continue;
            }
            match notice {
                Notice::Sessions(generation, sessions) => {
                    self.receive_sessions(generation, sessions)
                }
                Notice::Managed { operation, result } => self.managed(operation, result),
                Notice::ApprovalMode(generation, mode) => {
                    if generation == self.requests.approval_generation {
                        self.requests.approval_mode = mode;
                    }
                }
                Notice::RestrictedApprovalSaved {
                    session_id,
                    enabled,
                    result,
                } => {
                    self.requests.approval_update = false;
                    if self.model.active_session.as_deref() == Some(&session_id) {
                        self.refresh_approval_mode();
                        match result {
                            Ok(()) if enabled => self.status("本会话已启用完全授权（受限）"),
                            Ok(()) => self.status("本会话已切换为手动审批"),
                            Err(error) => self.status(&format!("未能确认审批模式：{error}")),
                        }
                    }
                }
                Notice::History {
                    request,
                    session_id,
                    page,
                    older,
                } => {
                    if self.model.active_session.as_deref() != Some(&session_id)
                        || !self.requests.finish(request)
                    {
                        continue;
                    }
                    self.history(page, older);
                }
                Notice::Event(event) => self.event(event),
                Notice::Sent {
                    request,
                    session_id,
                    text,
                    attachment_ids,
                    outcome,
                } => {
                    if self.model.active_session.as_deref() != Some(&session_id)
                        || !self.requests.finish(request)
                    {
                        continue;
                    }
                    self.sending = false;
                    let receipt = match &outcome {
                        crate::rpc::SendOutcome::Message(value)
                        | crate::rpc::SendOutcome::Queued(value) => value,
                    };
                    self.attachments
                        .drafts
                        .acknowledged(&session_id, &attachment_ids, receipt);
                    if read_control(self.control(EDITOR)) == text {
                        unsafe {
                            SetWindowTextW(self.control(EDITOR), wide("").as_ptr());
                        }
                    }
                    if let crate::rpc::SendOutcome::Message(message) = &outcome {
                        if !self
                            .model
                            .messages
                            .iter()
                            .any(|old| old["id"] == message["id"])
                        {
                            self.model.messages.push(message.clone());
                        }
                    }
                    self.interactions.sent(&outcome);
                    self.status(&self.interactions.summary());
                    self.render();
                }
                Notice::Cancelled {
                    request,
                    session_id,
                    cancelled,
                } => {
                    if self.model.active_session.as_deref() != Some(&session_id)
                        || !self.requests.finish(request)
                    {
                        continue;
                    }
                    if cancelled {
                        self.sending = false;
                        self.interactions.status = "idle".into();
                    }
                    self.status(if cancelled {
                        "已终止当前对话"
                    } else {
                        "当前对话已经停止"
                    });
                }
                Notice::Resolved {
                    token,
                    session_id,
                    result,
                } => {
                    if self.model.active_session.as_deref() == Some(&session_id) {
                        self.interactions.finish(&token, result);
                        self.status(&self.interactions.summary());
                    }
                }
                Notice::Created(id) => {
                    self.refresh_sessions();
                    self.open(id);
                }
                Notice::Error { request, error } => self.error(request, &error),
                Notice::Disconnected => self.disconnect(),
            }
        }
        // Run only after draining receipts, including send errors. Never set
        // loading while waiting for a send: lifecycle events must keep flowing.
        if let Some(id) = self.requests.take_deferred_open() {
            self.open(id);
        }
    }

    fn history(&mut self, page: crate::rpc::HistoryPage, older: bool) {
        if !older {
            self.interactions.restore(&page);
            self.model.working_directory =
                page.session["workingDirectory"].as_str().map(str::to_owned);
        }
        self.cursor = page.next_cursor;
        if older {
            let mut messages = page.messages;
            messages.retain(|message| {
                !self
                    .model
                    .messages
                    .iter()
                    .any(|old| old["id"] == message["id"])
            });
            messages.append(&mut self.model.messages);
            self.model.messages = messages;
        } else {
            self.model.messages = page.messages;
            self.streaming = page.streaming_text;
            self.requests.stream_id = None;
            self.last_sequence = page
                .event_cursor
                .as_ref()
                .and_then(|v| v["sequence"].as_u64())
                .unwrap_or(0);
            self.loading = false;
            self.status(&self.interactions.summary());
            for event in std::mem::take(&mut self.pending_events) {
                if event["sessionId"].as_str() == self.model.active_session.as_deref() {
                    self.active_event(event);
                }
            }
        }
        self.render_with_scroll(!older);
    }

    fn error(&mut self, request: Option<crate::controller::Request>, error: &str) {
        if let Some(request) = request {
            if !self.requests.finish(request) {
                return;
            }
            match request.kind {
                crate::controller::RequestKind::Open => {
                    self.loading = false;
                    self.pending_events.clear();
                    self.render_directory();
                }
                crate::controller::RequestKind::Send => {
                    self.sending = false;
                }
                crate::controller::RequestKind::Cancel => {}
                crate::controller::RequestKind::Older => {}
            }
        }
        self.status(error);
    }
}

pub use appearance::run_native_chat_window;

#[cfg(test)]
#[path = "native_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "session_native_tests.rs"]
mod session_tests;
