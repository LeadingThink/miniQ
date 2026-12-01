use crate::{chat::ChatViewModel, controller::{self, Bridge, Command, Notice}, rpc::RpcClient, tray};
use serde_json::Value;
use std::{cell::Cell, ptr::{null, null_mut}, sync::mpsc::TryRecvError};
use tokio::runtime::Handle;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    Graphics::Gdi::{GetStockObject, DEFAULT_GUI_FONT, COLOR_WINDOW},
    System::LibraryLoader::GetModuleHandleW,
    UI::{Controls::EM_SETLIMITTEXT, Input::KeyboardAndMouse::EnableWindow, WindowsAndMessaging::*},
};

const SESSIONS: usize = 1001;
const MESSAGES: usize = 1002;
const EDITOR: usize = 1003;
const SEND: usize = 1004;
const OLDER: usize = 1005;
const NEW: usize = 1006;
const PREVIEW: usize = 1007;
const STATUS: usize = 1008;
const REFRESH: usize = 1009;

thread_local! { static DISPATCHING_STATE: Cell<bool> = const { Cell::new(false) }; }
struct DispatchGuard;
impl DispatchGuard {
    fn enter() -> Option<Self> {
        DISPATCHING_STATE.with(|busy| if busy.replace(true) { None } else { Some(Self) })
    }
}
impl Drop for DispatchGuard {
    fn drop(&mut self) { DISPATCHING_STATE.with(|busy| busy.set(false)); }
}

struct Window {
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
        if self.disconnected || request.generation != self.generation { return false; }
        let slot = self.slot(request.kind);
        if *slot != Some(request) { return false; }
        *slot = None;
        true
    }
}

pub fn wide(text: &str) -> Vec<u16> { text.encode_utf16().chain(Some(0)).collect() }

impl Window {
    fn control(&self, id: usize) -> HWND {
        self.controls.iter().find(|(key, _)| *key == id).map(|(_, hwnd)| *hwnd).unwrap_or(null_mut())
    }
    fn status(&self, text: &str) { unsafe { SetWindowTextW(self.control(STATUS), wide(text).as_ptr()); } }
    fn command(&mut self, command: Command) {
        if self.requests.disconnected { self.status("后台连接已断开，请重启应用"); return; }
        if self.bridge.commands.send(command).is_err() { self.disconnect(); }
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
        unsafe { EnableWindow(self.control(SEND), 0); }
        self.render();
        self.status("后台连接已断开，请重启应用");
    }
    fn clear_stream(&mut self) {
        self.streaming.clear();
        self.requests.stream_id = None;
    }
    fn open(&mut self, id: String) {
        if self.requests.disconnected { self.status("后台连接已断开，请重启应用"); return; }
        self.requests.generation += 1;
        self.requests.older = None;
        self.requests.send = None;
        self.sending = false;
        unsafe { EnableWindow(self.control(SEND), 1); }
        self.model.active_session = Some(id.clone());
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
    }
    fn render(&self) {
        let mut text = String::new();
        for message in &self.model.messages {
            let role = message["role"].as_str().unwrap_or("消息");
            let content = message["content"].as_str().unwrap_or("");
            text.push_str(&format!("【{role}】\r\n{}\r\n\r\n", content.replace('\n', "\r\n")));
        }
        if !self.streaming.is_empty() { text.push_str(&format!("【assistant · 生成中】\r\n{}", self.streaming)); }
        unsafe { SetWindowTextW(self.control(MESSAGES), wide(&text).as_ptr()); }
    }
    fn event(&mut self, event: Value) {
        if self.requests.disconnected { return; }
        if event["type"] == "remote_resync" {
            if let Some(id) = self.model.active_session.clone() { self.open(id); }
            self.command(Command::Refresh);
            return;
        }
        if event["sessionId"].as_str() != self.model.active_session.as_deref() { return; }
        if self.loading { self.pending_events.push(event); return; }
        let sequence = event["eventCursor"]["sequence"].as_u64().unwrap_or(0);
        if sequence != 0 && sequence <= self.last_sequence { return; }
        self.last_sequence = sequence;
        match event["type"].as_str().unwrap_or("") {
            "assistant_delta" | "assistant_replaced" => {
                let Some(id) = event["messageId"].as_str() else { return; };
                if self.requests.stream_id.as_deref().is_some_and(|old| old != id) { self.clear_stream(); }
                self.requests.stream_id = Some(id.to_owned());
                if event["type"] == "assistant_replaced" {
                    if let Some(text) = event["text"].as_str() { self.streaming = text.to_owned(); }
                } else if let Some(delta) = event["delta"].as_str() { self.streaming.push_str(delta); }
            }
            "message_created" => {
                let message = event["message"].clone();
                if message["role"] == "assistant" && self.requests.stream_id.is_some()
                    && message["id"].as_str() == self.requests.stream_id.as_deref() { self.clear_stream(); }
                if !self.model.messages.iter().any(|old| old["id"] == message["id"]) { self.model.messages.push(message); }
            }
            "turn_completed" => { self.clear_stream(); self.status("已完成"); }
            "turn_failed" => { self.clear_stream(); self.status(&format!("执行失败：{}", event["error"])); }
            "session_restored" | "session_rewritten" => {
                if let Some(id) = self.model.active_session.clone() { self.open(id); }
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
                Err(TryRecvError::Disconnected) => { self.disconnect(); break; }
            };
            if self.requests.disconnected { continue; }
            match notice {
                Notice::Sessions(sessions) => {
                    self.model.sessions = sessions;
                    unsafe {
                        SendMessageW(self.control(SESSIONS), LB_RESETCONTENT, 0, 0);
                        for (index, session) in self.model.sessions.iter().enumerate() {
                            let title = wide(session.title.as_deref().unwrap_or("未命名会话"));
                            SendMessageW(self.control(SESSIONS), LB_ADDSTRING, 0, title.as_ptr() as isize);
                            if self.model.active_session.as_deref() == Some(&session.id) { SendMessageW(self.control(SESSIONS), LB_SETCURSEL, index, 0); }
                        }
                    }
                    if self.model.active_session.is_none() {
                        if let Some(session) = self.model.sessions.first() { self.open(session.id.clone()); }
                        else { self.status("没有会话：点击新建，选择一个项目目录"); }
                    }
                }
                Notice::History { request, session_id, page, older } => {
                    if self.model.active_session.as_deref() != Some(&session_id) || !self.requests.finish(request) { continue; }
                    self.history(page, older);
                }
                Notice::Event(event) => self.event(event),
                Notice::Sent { request, session_id, text } => {
                    if self.model.active_session.as_deref() != Some(&session_id) || !self.requests.finish(request) { continue; }
                    self.sending = false;
                    unsafe { EnableWindow(self.control(SEND), 1); }
                    if read_control(self.control(EDITOR)) == text { unsafe { SetWindowTextW(self.control(EDITOR), wide("").as_ptr()); } }
                    self.status("消息已提交");
                }
                Notice::Created(id) => { self.command(Command::Refresh); self.open(id); }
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
            for event in std::mem::take(&mut self.pending_events) { self.event(event); }
        }
        self.render();
    }

    fn error(&mut self, request: Option<crate::controller::Request>, error: &str) {
        if let Some(request) = request {
            if !self.requests.finish(request) { return; }
            match request.kind {
                crate::controller::RequestKind::Open => {
                    self.loading = false;
                    self.pending_events.clear();
                }
                crate::controller::RequestKind::Send => {
                    self.sending = false;
                    unsafe { EnableWindow(self.control(SEND), 1); }
                }
                crate::controller::RequestKind::Older => {}
            }
        }
        self.status(error);
    }
}

pub fn run_native_chat_window(title: &str, client: RpcClient, model: ChatViewModel, runtime: Handle) -> Result<(), String> {
    let mut state = Box::new(Window {
        bridge: controller::start(client, &runtime), model, controls: Vec::new(), streaming: String::new(),
        cursor: None, sending: false, pending_events: Vec::new(), loading: false, last_sequence: 0,
        requests: Requests::default(),
    });
    unsafe {
        let instance = GetModuleHandleW(null());
        let class = wide("miniQLegacyWindow");
        let window_class = WNDCLASSW {
            lpfnWndProc: Some(procedure), hInstance: instance, hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: (COLOR_WINDOW + 1) as _, lpszClassName: class.as_ptr(), ..std::mem::zeroed()
        };
        if RegisterClassW(&window_class) == 0 { return Err("注册原生窗口失败".into()); }
        let hwnd = CreateWindowExW(0, class.as_ptr(), wide(title).as_ptr(), WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT, CW_USEDEFAULT, 1100, 760, null_mut(), null_mut(), instance, (&mut *state as *mut Window).cast());
        if hwnd.is_null() { return Err("创建原生窗口失败".into()); }
        if let Err(error) = tray::install(hwnd) { DestroyWindow(hwnd); return Err(error); }
        if SetTimer(hwnd, 1, 50, None) == 0 {
            DestroyWindow(hwnd);
            return Err("创建 UI 通知定时器失败".into());
        }
        ShowWindow(hwnd, SW_SHOW);
        let mut message: MSG = std::mem::zeroed();
        loop {
            let result = GetMessageW(&mut message, null_mut(), 0, 0);
            if result == -1 { DestroyWindow(hwnd); return Err("Win32 消息循环失败".into()); }
            if result == 0 { break; }
            if IsDialogMessageW(hwnd, &message) == 0 { TranslateMessage(&message); DispatchMessageW(&message); }
        }
    }
    Ok(())
}

unsafe extern "system" fn procedure(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if message == WM_NCCREATE {
        let create = &*(lparam as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
    }
    let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Window;
    if message == WM_NCDESTROY { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0); return DefWindowProcW(hwnd, message, wparam, lparam); }
    if pointer.is_null() { return DefWindowProcW(hwnd, message, wparam, lparam); }
    // Native controls and modal pickers pump messages synchronously. A nested
    // callback must not create another reference to Window until this borrow ends.
    let touches_state = matches!(message, WM_CREATE | WM_SIZE | WM_TIMER | WM_COMMAND);
    let _guard = if touches_state {
        match DispatchGuard::enter() { Some(guard) => Some(guard), None => return 0 }
    } else { None };
    match message {
        WM_CREATE => if create_controls(hwnd, &mut *pointer) { 0 } else { -1 },
        WM_SIZE => { layout(hwnd, &*pointer); 0 }
        WM_TIMER => { (*pointer).drain(); 0 }
        WM_COMMAND => { command(hwnd, &mut *pointer, wparam); 0 }
        WM_CLOSE => { ShowWindow(hwnd, SW_HIDE); 0 }
        WM_DESTROY => { KillTimer(hwnd, 1); tray::remove(hwnd); PostQuitMessage(0); 0 }
        _ if tray::handle_message(hwnd, message, wparam, lparam) => 0,
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

unsafe fn create_controls(hwnd: HWND, state: &mut Window) -> bool {
    let base = WS_CHILD | WS_VISIBLE | WS_TABSTOP;
    for (id, class, title, style) in [
        (NEW, "BUTTON", "新建", base), (REFRESH, "BUTTON", "刷新", base),
        (SESSIONS, "LISTBOX", "", base | WS_VSCROLL | LBS_NOTIFY as u32),
        (MESSAGES, "EDIT", "", base | WS_VSCROLL | ES_MULTILINE as u32 | ES_READONLY as u32),
        (EDITOR, "EDIT", "", base | WS_VSCROLL | ES_MULTILINE as u32 | ES_WANTRETURN as u32),
        (SEND, "BUTTON", "发送", base | BS_DEFPUSHBUTTON as u32),
        (OLDER, "BUTTON", "更早消息", base), (PREVIEW, "BUTTON", "预览文件", base),
        (STATUS, "STATIC", "连接中…", WS_CHILD | WS_VISIBLE),
    ] {
        let control = CreateWindowExW(WS_EX_CLIENTEDGE, wide(class).as_ptr(), wide(title).as_ptr(), style,
            0, 0, 0, 0, hwnd, id as _, GetModuleHandleW(null()), null());
        if control.is_null() { return false; }
        SendMessageW(control, WM_SETFONT, GetStockObject(DEFAULT_GUI_FONT) as usize, 1);
        if class == "EDIT" { SendMessageW(control, EM_SETLIMITTEXT, 0x7fff_fffe, 0); }
        state.controls.push((id, control));
    }
    layout(hwnd, state);
    true
}

unsafe fn layout(hwnd: HWND, state: &Window) {
    let mut rect = std::mem::zeroed(); GetClientRect(hwnd, &mut rect);
    let w = rect.right.max(520); let h = rect.bottom.max(360);
    for (id, x, y, width, height) in [
        (NEW, 8, 8, 105, 30), (REFRESH, 120, 8, 105, 30),
        (SESSIONS, 8, 46, 217, h - 78), (OLDER, 237, 8, 110, 30),
        (PREVIEW, 355, 8, 110, 30), (MESSAGES, 237, 46, w - 245, h - 208),
        (EDITOR, 237, h - 154, w - 340, 114), (SEND, w - 95, h - 154, 87, 36),
        (STATUS, 8, h - 28, w - 16, 24),
    ] { MoveWindow(state.control(id), x, y, width, height, 1); }
}

fn command(hwnd: HWND, state: &mut Window, wparam: usize) {
    match wparam & 0xffff {
        SESSIONS if wparam >> 16 == LBN_SELCHANGE as usize => {
            let index = unsafe { SendMessageW(state.control(SESSIONS), LB_GETCURSEL, 0, 0) };
            if index >= 0 { if let Some(session) = state.model.sessions.get(index as usize) { state.open(session.id.clone()); } }
        }
        SEND if !state.sending && !state.loading && !state.requests.disconnected => {
            let text = read_control(state.control(EDITOR));
            if text.trim().is_empty() { return; }
            let Some(session_id) = state.model.active_session.clone() else { state.status("请先新建或选择会话"); return; };
            state.sending = true;
            unsafe { EnableWindow(state.control(SEND), 0); }
            let request = state.requests.begin(crate::controller::RequestKind::Send);
            state.command(Command::Send { request, session_id, text });
        }
        REFRESH => state.command(Command::Refresh),
        OLDER if !state.loading && state.requests.older.is_none() && !state.requests.disconnected => {
            if let (Some(session_id), Some(before)) = (state.model.active_session.clone(), state.cursor.clone()) {
                let request = state.requests.begin(crate::controller::RequestKind::Older);
                state.command(Command::Older { request, session_id, before });
            }
        }
        NEW => match crate::preview::choose_directory(hwnd) {
            Ok(Some(path)) => state.command(Command::Create(path.to_string_lossy().into_owned())),
            Err(error) => state.status(&error), _ => {}
        },
        PREVIEW => if let Err(error) = crate::preview::open_dialog(hwnd) { state.status(&error); },
        _ => {}
    }
}

fn read_control(hwnd: HWND) -> String {
    unsafe {
        let length = GetWindowTextLengthW(hwnd).max(0) as usize;
        let mut buffer = vec![0u16; length + 1];
        let copied = GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32).max(0) as usize;
        String::from_utf16_lossy(&buffer[..copied])
    }
}

#[cfg(test)]
mod request_tests {
    use super::*;
    use crate::controller::RequestKind;

    #[test]
    fn returning_to_session_rejects_old_generation() {
        let mut requests = Requests::default();
        requests.generation = 1;
        let first_a = requests.begin(RequestKind::Open);
        requests.generation = 2;
        let b = requests.begin(RequestKind::Open);
        requests.generation = 3;
        let current_a = requests.begin(RequestKind::Open);
        assert!(!requests.finish(first_a));
        assert!(!requests.finish(b));
        assert_eq!(requests.open, Some(current_a));
        assert!(requests.finish(current_a));
        assert!(!requests.finish(current_a));
    }

    #[test]
    fn stale_request_cannot_finish_new_or_unrelated_operation() {
        let mut requests = Requests::default();
        let old_send = requests.begin(RequestKind::Send);
        let send = requests.begin(RequestKind::Send);
        let open = requests.begin(RequestKind::Open);
        let older = requests.begin(RequestKind::Older);
        assert!(!requests.finish(old_send));
        assert!(requests.finish(older));
        assert_eq!(requests.send, Some(send));
        assert_eq!(requests.open, Some(open));
        requests.disconnected = true;
        assert!(!requests.finish(send));
        assert!(!requests.finish(open));
    }
}