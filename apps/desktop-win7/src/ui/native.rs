use crate::{
    chat::ChatViewModel,
    controller::{Bridge, Command, Notice},
    rpc::RpcClient,
    tray,
};
use serde_json::Value;
use std::{cell::Cell, ptr::null, sync::mpsc::TryRecvError};
use tokio::runtime::Handle;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    Graphics::Gdi::InvalidateRect,
    UI::WindowsAndMessaging::*,
};

#[path = "appearance.rs"]
mod appearance;
#[path = "model_status.rs"]
mod model_status;
use super::layout::*;
use appearance::{create_controls, layout, read_control, Appearance};
use model_status::SettingsSnapshot;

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
}

#[derive(Default)]
struct Requests {
    generation: u64,
    next_id: u64,
    open: Option<crate::controller::Request>,
    older: Option<crate::controller::Request>,
    send: Option<crate::controller::Request>,
    stream_id: Option<String>,
    disconnected: bool,
}

impl Requests {
    fn begin(&mut self, kind: crate::controller::RequestKind) -> crate::controller::Request {
        self.next_id += 1;
        let request = crate::controller::Request { generation: self.generation, id: self.next_id, kind };
        *self.slot(kind) = Some(request);
        request
    }

    fn slot(&mut self, kind: crate::controller::RequestKind) -> &mut Option<crate::controller::Request> {
        match kind {
            crate::controller::RequestKind::Open => &mut self.open,
            crate::controller::RequestKind::Older => &mut self.older,
            crate::controller::RequestKind::Send => &mut self.send,
        }
    }

    fn finish(&mut self, request: crate::controller::Request) -> bool {
        if self.disconnected || request.generation != self.generation {
            return false;
        }
        let slot = self.slot(request.kind);
        if *slot != Some(request) {
            return false;
        }
        *slot = None;
        true
    }
}

pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

impl Window {
    fn poll(&mut self, hwnd: HWND) {
        self.drain();
        self.settings_snapshot.poll();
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
        if self.requests.disconnected {
            self.status("后台连接已断开，请重启应用");
            return;
        }
        self.requests.generation += 1;
        self.requests.older = None;
        self.requests.send = None;
        self.sending = false;
        self.model.active_session = Some(id.clone());
        self.settings_snapshot.open(Some(id.clone()));
        self.model.messages.clear();
        self.clear_stream();
        self.last_sequence = 0;
        self.cursor = None;
        self.loading = true;
        self.pending_events.clear();
        self.status("正在读取会话…");
        self.render();
        let request = self.requests.begin(crate::controller::RequestKind::Open);
        self.command(Command::Open { request, session_id: id });
        self.sync_controls();
    }
    fn event(&mut self, event: Value) {
        if self.requests.disconnected {
            return;
        }
        if self.settings_snapshot.event(&event) {
            return;
        }
        if event["type"] == "remote_resync" {
            self.settings_snapshot.refresh();
            if let Some(id) = self.model.active_session.clone() {
                self.open(id);
            }
            self.command(Command::Refresh);
            return;
        }
        if event["sessionId"].as_str() != self.model.active_session.as_deref() {
            return;
        }
        if self.loading {
            self.pending_events.push(event);
            return;
        }
        let sequence = event["eventCursor"]["sequence"].as_u64().unwrap_or(0);
        if sequence != 0 && sequence <= self.last_sequence {
            return;
        }
        self.last_sequence = sequence;
        match event["type"].as_str().unwrap_or("") {
            "assistant_delta" | "assistant_replaced" => {
                let Some(id) = event["messageId"].as_str() else {
                    return;
                };
                if self.requests.stream_id.as_deref().is_some_and(|old| old != id) {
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
                if !self.model.messages.iter().any(|old| old["id"] == message["id"]) {
                    self.model.messages.push(message);
                }
            }
            "turn_completed" => {
                self.clear_stream();
                self.status("已完成");
            }
            "turn_failed" => {
                self.clear_stream();
                self.status(&format!("执行失败：{}", event["error"]));
            }
            "session_restored" | "session_rewritten" => {
                if let Some(id) = self.model.active_session.clone() {
                    self.open(id);
                }
                return;
            }
            "approval_requested" => self.status("任务正在等待授权；当前原生客户端尚不提供审批操作"),
            "question_requested" => self.status("任务正在等待回答；当前原生客户端尚不提供问答操作"),
            "session_status_changed" => self.status(&format!("会话状态：{}", event["status"])),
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
                Notice::Sessions(sessions) => {
                    self.model.sessions = sessions;
                    unsafe {
                        SendMessageW(self.control(SESSIONS), LB_RESETCONTENT, 0, 0);
                        for (index, session) in self.model.sessions.iter().enumerate() {
                            let title = wide(session.title.as_deref().unwrap_or("未命名会话"));
                            SendMessageW(self.control(SESSIONS), LB_ADDSTRING, 0, title.as_ptr() as isize);
                            if self.model.active_session.as_deref() == Some(&session.id) {
                                SendMessageW(self.control(SESSIONS), LB_SETCURSEL, index, 0);
                            }
                        }
                    }
                    if self.model.active_session.is_none() {
                        if let Some(session) = self.model.sessions.first() {
                            self.open(session.id.clone());
                        } else {
                            self.status("没有会话：点击新建，选择一个项目目录");
                        }
                    }
                }
                Notice::History { request, session_id, page, older } => {
                    if self.model.active_session.as_deref() != Some(&session_id) || !self.requests.finish(request) {
                        continue;
                    }
                    self.history(page, older);
                }
                Notice::Event(event) => self.event(event),
                Notice::Sent { request, session_id, text } => {
                    if self.model.active_session.as_deref() != Some(&session_id) || !self.requests.finish(request) {
                        continue;
                    }
                    self.sending = false;
                    if read_control(self.control(EDITOR)) == text {
                        unsafe {
                            SetWindowTextW(self.control(EDITOR), wide("").as_ptr());
                        }
                    }
                    self.status("消息已提交");
                }
                Notice::Created(id) => {
                    self.command(Command::Refresh);
                    self.open(id);
                }
                Notice::Error { request, error } => self.error(request, &error),
                Notice::Disconnected => self.disconnect(),
            }
        }
    }

    fn history(&mut self, page: crate::rpc::HistoryPage, older: bool) {
        self.cursor = page.next_cursor;
        if older {
            let mut messages = page.messages;
            messages.retain(|message| !self.model.messages.iter().any(|old| old["id"] == message["id"]));
            messages.append(&mut self.model.messages);
            self.model.messages = messages;
        } else {
            self.model.messages = page.messages;
            self.streaming = page.streaming_text;
            self.requests.stream_id = None;
            self.last_sequence = page.event_cursor.as_ref().and_then(|v| v["sequence"].as_u64()).unwrap_or(0);
            self.loading = false;
            self.status("已连接");
            for event in std::mem::take(&mut self.pending_events) {
                self.event(event);
            }
        }
        self.render();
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
                }
                crate::controller::RequestKind::Send => {
                    self.sending = false;
                }
                crate::controller::RequestKind::Older => {}
            }
        }
        self.status(error);
    }
}

pub use appearance::run_native_chat_window;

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

unsafe extern "system" fn procedure(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if message == WM_NCCREATE {
        let create = &*(lparam as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
    }
    let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Window;
    if message == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    if pointer.is_null() {
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    // Native controls and modal pickers pump messages synchronously. A nested
    // callback must not create another reference to Window until this borrow ends.
    // Lifecycle messages deliberately bypass this guard: a nested DestroyWindow
    // must always remove the tray icon, cancel the timer and terminate the loop.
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

fn command(hwnd: HWND, state: &mut Window, wparam: usize) {
    match wparam & 0xffff {
        SESSIONS if wparam >> 16 == LBN_SELCHANGE as usize => {
            let index = unsafe { SendMessageW(state.control(SESSIONS), LB_GETCURSEL, 0, 0) };
            if index >= 0 {
                if let Some(session) = state.model.sessions.get(index as usize) {
                    state.open(session.id.clone());
                }
            }
        }
        SETTINGS => state.show_settings(hwnd),
        SEND if !state.sending && !state.loading && !state.requests.disconnected => {
            state.settings_snapshot.poll();
            if !state.settings_snapshot.ready() {
                state.status("请先在“模型设置”中配置 API 地址和模型，再发送消息");
                state.show_settings(hwnd);
                return;
            }
            let text = read_control(state.control(EDITOR));
            if text.trim().is_empty() {
                return;
            }
            let Some(session_id) = state.model.active_session.clone() else {
                state.status("请先新建或选择会话");
                return;
            };
            state.sending = true;
            let request = state.requests.begin(crate::controller::RequestKind::Send);
            state.command(Command::Send { request, session_id, text });
        }
        REFRESH => {
            state.settings_snapshot.refresh();
            state.command(Command::Refresh);
        }
        OLDER if !state.loading && state.requests.older.is_none() && !state.requests.disconnected => {
            if let (Some(session_id), Some(before)) = (state.model.active_session.clone(), state.cursor.clone()) {
                let request = state.requests.begin(crate::controller::RequestKind::Older);
                state.command(Command::Older { request, session_id, before });
            }
        }
        NEW => match crate::preview::choose_directory(hwnd) {
            Ok(Some(path)) => state.command(Command::Create(path.to_string_lossy().into_owned())),
            Err(error) => state.status(&error),
            _ => {}
        },
        PREVIEW => {
            if let Err(error) = crate::preview::open_dialog(hwnd) {
                state.status(&error);
            }
        }
        _ => {}
    }
}
