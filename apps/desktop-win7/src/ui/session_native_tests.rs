use super::*;
use crate::{connection::LocalDaemonEndpoint, controller::RequestKind, sessions::Change};
use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use std::{
    ptr::null_mut,
    time::{Duration, Instant},
};
use tokio_tungstenite::tungstenite::Message;

#[path = "sidebar_native_tests.rs"]
mod sidebar_tests;

struct Fixture {
    state: Box<Window>,
    hwnd: HWND,
    server: tokio::task::JoinHandle<()>,
    _runtime: tokio::runtime::Runtime,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.hwnd);
        }
        self.server.abort();
    }
}
fn long_directory() -> String {
    format!("C:\\用户\\{}\\项目🦀", "完整的工作目录\\".repeat(60))
}
fn fixture() -> Fixture {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (client, server) = runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = LocalDaemonEndpoint { port: listener.local_addr().unwrap().port(), token: "test".into() };
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            while let Some(Ok(Message::Text(text))) = socket.next().await {
                let request: Value = serde_json::from_str(&text).unwrap();
                let result = match request["method"].as_str().unwrap() {
                    "session.list" => json!({"sessions":[]}),
                    "session.open" if request["params"]["sessionId"] == "error" => {
                        socket.send(Message::Text(json!({
                            "jsonrpc":"2.0","id":request["id"],
                            "error":{"code":-32603,"message":"open denied"}
                        }).to_string().into())).await.unwrap();
                        continue;
                    }
                    "session.open" => json!({"messages":[],"session":{
                        "id":request["params"]["sessionId"],"status":"idle",
                        "workingDirectory":match request["params"]["sessionId"].as_str() {
                            Some("a") => Some(long_directory()),
                            Some("b") => Some("D:/另一个项目".into()),
                            Some("new") => Some("C:/new-project".into()),
                            _ => None,
                        }
                    }}),
                    "settings.get" | "session.modelGet" => json!({}),
                    "session.approval.get" => {
                        if request["params"]["sessionId"] == "a" {
                            json!({"mode":"restrictedAuto","effective":"restrictedAuto"})
                        } else {
                            json!({"mode":null,"effective":"auto"})
                        }
                    }
                    "workspace.open" => json!({"id":"workspace-new"}),
                    "session.create" => {
                        assert_eq!(request["params"], json!({"workspaceId":"workspace-new"}));
                        json!({"id":"new"})
                    }
                    "session.rename" => json!({"id":request["params"]["sessionId"],"title":request["params"]["title"]}),
                    "session.delete" => {
                        assert!(matches!(
                            request["params"]["sessionId"].as_str(),
                            Some("a" | "error")
                        ));
                        json!({"deleted":true})
                    }
                    other => panic!("unexpected {other}"),
                };
                let response = if request["method"] == "session.rename" {
                    json!({"jsonrpc":"2.0","id":request["id"],"error":{"code":-32603,"message":"denied"}})
                } else {
                    json!({"jsonrpc":"2.0","id":request["id"],"result":result})
                };
                socket.send(Message::Text(response.to_string().into())).await.unwrap();
            }
        });
        (RpcClient::connect(&endpoint).await.unwrap(), server)
    });
    let mut state = Box::new(Window {
        bridge: crate::controller::start(client.clone(), runtime.handle()),
        settings_snapshot: SettingsSnapshot::start(client.clone(), runtime.handle()),
        client,
        runtime: runtime.handle().clone(),
        appearance: unsafe { Appearance::new() },
        model: ChatViewModel::default(),
        controls: vec![],
        streaming: String::new(),
        cursor: None,
        sending: false,
        pending_events: vec![],
        loading: false,
        last_sequence: 0,
        requests: Requests::default(),
        interactions: SessionInteraction::default(),
        interaction_window: None,
        skill_window: None,
        search_window: None,
        attachments: Default::default(),
        sessions: Default::default(),
        dialogs: Default::default(),
    });
    let hwnd = unsafe {
        let class = wide("miniQSessionNativeTests");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        RegisterClassW(&wc);
        CreateWindowExW(
            0,
            class.as_ptr(),
            wide("").as_ptr(),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            1100,
            760,
            null_mut(),
            null_mut(),
            null_mut(),
            (&mut *state as *mut Window).cast(),
        )
    };
    assert!(!hwnd.is_null());
    state.sessions.refresh(); // Ignore the startup list.
    state.model.active_session = Some("a".into());
    state.model.sessions =
        serde_json::from_value(json!([{"id":"a","title":"A"},{"id":"b","title":"B"}])).unwrap();
    state.interactions.status = "idle".into();
    state.sync_controls();
    Fixture {
        state,
        hwnd,
        server,
        _runtime: runtime,
    }
}
fn input(state: &Window, text: &str) {
    unsafe {
        SetWindowTextW(state.control(EDITOR), wide(text).as_ptr());
    }
}
fn rename_nested(owner: HWND, _: &str) -> Result<Option<String>, String> {
    // This would mutate list generation without the owner's DispatchGuard.
    unsafe {
        SendMessageW(owner, WM_COMMAND, REFRESH, 0);
    }
    Ok(Some(" 新标题🦀 ".into()))
}
fn reject(_: HWND, _: &str) -> bool {
    false
}
fn confirm(_: HWND, _: &str) -> bool {
    true
}
fn wait_open(state: &mut Window) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while state.loading {
        assert!(Instant::now() < deadline);
        state.drain();
        std::thread::yield_now();
    }
}

#[test]
fn session_native_approval_label_follows_rpc_and_navigation() {
    let mut f = fixture();
    for (id, mode, label) in [
        ("a", "restrictedAuto", "完全授权（受限）"),
        ("b", "auto", "审批模式"),
    ] {
        f.state.open(id.into());
        assert!(f.state.requests.approval_mode.is_none());
        wait_open(&mut f.state);
        let deadline = Instant::now() + Duration::from_secs(5);
        while f.state.requests.approval_mode.as_deref() != Some(mode) {
            assert!(Instant::now() < deadline);
            f.state.drain();
            std::thread::yield_now();
        }
        f.state.sync_controls();
        assert_eq!(read_control(f.state.control(APPROVAL_MODE)), label);
        assert!(f.state.can_change_approval());
    }
}
#[test]
fn session_native_buttons_guard_reentry_target_capture_and_failure_draft() {
    let mut f = fixture();
    input(&f.state, "A draft");
    f.state.dialogs.rename = rename_nested;
    f.state.dialogs.confirm = reject;
    let generation = f.state.sessions.list_generation;
    unsafe {
        SendMessageW(f.state.control(RENAME), BM_CLICK, 0, 0);
    }
    assert_eq!(f.state.sessions.list_generation, generation);
    let operation = f.state.sessions.pending.clone().unwrap();
    assert_eq!(operation.session_id, "a");
    assert_eq!(operation.change, Change::Rename("新标题🦀".into()));
    assert!(!f.state.can_manage(true));
    f.state.open("b".into());
    wait_open(&mut f.state);
    input(&f.state, "B draft");
    let deadline = Instant::now() + Duration::from_secs(5);
    while f.state.sessions.pending.is_some() {
        assert!(Instant::now() < deadline);
        f.state.drain();
        std::thread::yield_now();
    }
    assert_eq!(f.state.model.sessions[0].title.as_deref(), Some("A"));
    assert_eq!(read_control(f.state.control(EDITOR)), "B draft");
    f.state.open("a".into());
    wait_open(&mut f.state);
    assert_eq!(read_control(f.state.control(EDITOR)), "A draft");
    unsafe {
        SendMessageW(f.state.control(DELETE), BM_CLICK, 0, 0);
    }
    assert!(f.state.sessions.pending.is_none(), "cancel sends nothing");
    assert!(f.state.model.active_session.is_some());
}
#[test]
fn session_native_delete_button_rpc_confirmation_converges_only_target() {
    let mut f = fixture();
    f.state.dialogs.confirm = confirm;
    f.state.interactions.status = "waiting_approval".into();
    f.state.interactions.pending.push(
        crate::interaction::Pending::approval(json!({"approval":{"id":"approval"}})).unwrap(),
    );
    f.state.interactions.queue.push(json!({"id":"queued"}));
    input(&f.state, "A removed");
    f.state
        .sessions
        .drafts
        .insert("b".into(), "B retained".into());
    f.state.sync_controls();
    unsafe {
        assert_ne!(
            windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(
                f.state.control(DELETE)
            ),
            0
        );
        SendMessageW(f.state.control(DELETE), BM_CLICK, 0, 0);
    }
    assert_eq!(f.state.sessions.pending.as_ref().unwrap().session_id, "a");
    let deadline = Instant::now() + Duration::from_secs(5);
    while f.state.sessions.alive("a") {
        assert!(Instant::now() < deadline);
        f.state.drain();
        std::thread::yield_now();
    }
    wait_open(&mut f.state);
    assert_eq!(f.state.model.active_session.as_deref(), Some("b"));
    assert_eq!(read_control(f.state.control(EDITOR)), "B retained");
    assert!(f.state.sessions.alive("b"));
    assert!(f.state.sessions.pending.is_none());
}

#[test]
fn session_native_open_failure_remains_deletable() {
    let mut f = fixture();
    f.state
        .model
        .sessions
        .push(serde_json::from_value(json!({"id":"error","title":"Unreadable session"})).unwrap());
    f.state.dialogs.confirm = confirm;
    f.state.open("error".into());
    wait_open(&mut f.state);

    assert_eq!(f.state.model.active_session.as_deref(), Some("error"));
    assert_eq!(f.state.interactions.status, "");
    assert!(f.state.can_manage(true));
    f.state.sync_controls();
    unsafe {
        assert_ne!(
            windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(
                f.state.control(DELETE)
            ),
            0
        );
        SendMessageW(f.state.control(DELETE), BM_CLICK, 0, 0);
    }

    let deadline = Instant::now() + Duration::from_secs(5);
    while f.state.sessions.alive("error") {
        assert!(Instant::now() < deadline);
        f.state.drain();
        std::thread::yield_now();
    }
    assert!(!f.state.sessions.alive("error"));
}
#[test]
fn session_native_failure_belongs_to_a_without_replacing_b_running_status() {
    let mut f = fixture();
    let operation = f
        .state
        .sessions
        .begin("a".into(), Change::Rename("new".into()))
        .unwrap();
    f.state.open("b".into());
    wait_open(&mut f.state);
    f.state
        .event(json!({"type":"session_status_changed","sessionId":"b","status":"running"}));
    let running = read_control(f.state.control(STATUS));
    assert_eq!(f.state.interactions.status, "running");
    f.state.managed(operation, Err("A denied🦀".into()));
    assert_eq!(read_control(f.state.control(STATUS)), running);
    assert!(!running.contains("denied"));
    assert_eq!(f.state.sessions.errors["a"], "A denied🦀");
    f.state.open("a".into());
    wait_open(&mut f.state);
    let status = read_control(f.state.control(STATUS));
    assert!(status.contains("会话 a 操作失败：A denied🦀"), "{status}");
    f.state
        .event(json!({"type":"session_status_changed","sessionId":"a","status":"running"}));
    assert!(read_control(f.state.control(STATUS)).contains("A denied🦀"));
    f.state
        .sessions
        .begin("a".into(), Change::Rename("retry".into()))
        .unwrap();
    f.state.status(&f.state.interactions.summary());
    assert!(!read_control(f.state.control(STATUS)).contains("denied"));
}
#[test]
fn session_native_metadata_before_loading_filter_and_stale_history_last_new() {
    let mut f = fixture();
    input(&f.state, "A draft");
    f.state.loading = true;
    f.state
        .event(json!({"type":"session_renamed","sessionId":"b","title":"B new"}));
    assert_eq!(f.state.model.sessions[1].title.as_deref(), Some("B new"));
    assert!(f.state.pending_events.is_empty());
    f.state.sessions.drafts.insert("b".into(), "B draft".into());
    let stale = f.state.requests.begin(RequestKind::Open);
    let older = f.state.requests.begin(RequestKind::Older);
    f.state
        .event(json!({"type":"session_deleted","sessionId":"a"}));
    assert!(!f.state.requests.finish(stale));
    assert!(!f.state.requests.finish(older));
    assert_eq!(f.state.model.active_session.as_deref(), Some("b"));
    assert_eq!(read_control(f.state.control(EDITOR)), "B draft");
    f.state
        .event(json!({"type":"session_deleted","sessionId":"b"}));
    assert!(f.state.model.active_session.is_none());
    assert!(f.state.model.messages.is_empty());
    assert!(f.state.cursor.is_none());
    assert!(read_control(f.state.control(EDITOR)).is_empty());
    assert_eq!(read_control(f.state.control(DIRECTORY)), "请新建或选择会话");
    assert!(
        f.state.requests.can_navigate(),
        "last deletion must allow NEW"
    );
    f.state.command(Command::Create("C:/new-project".into()));
    let deadline = Instant::now() + Duration::from_secs(5);
    while f.state.model.active_session.is_none() {
        assert!(Instant::now() < deadline);
        f.state.drain();
        std::thread::yield_now();
    }
    wait_open(&mut f.state);
    assert_eq!(f.state.model.active_session.as_deref(), Some("new"));
    assert_eq!(read_control(f.state.control(DIRECTORY)), "C:/new-project");
    assert!(!f.state.sessions.alive("a"));
}

#[test]
fn session_directory_native_is_read_only_selectable_and_stable_during_rendering() {
    use windows_sys::Win32::UI::Controls::{EM_GETSEL, EM_SETSEL};
    let mut f = fixture();
    f.state.open("a".into());
    wait_open(&mut f.state);
    let directory = f.state.control(DIRECTORY);
    assert_eq!(read_control(directory), long_directory());
    unsafe {
        let style = GetWindowLongPtrW(directory, GWL_STYLE) as u32;
        assert_ne!(style & ES_READONLY as u32, 0);
        assert_ne!(style & ES_AUTOHSCROLL as u32, 0);
        crate::ui::text_edit::assert_select_all(directory);
        SendMessageW(directory, WM_CHAR, 'x' as usize, 0);
        assert_eq!(read_control(directory), long_directory());
        SendMessageW(directory, EM_SETSEL, 4, 12);
        f.state.streaming = "回复内容".into();
        f.state.render();
        let (mut start, mut end) = (0u32, 0u32);
        SendMessageW(
            directory,
            EM_GETSEL,
            (&mut start as *mut u32) as usize,
            (&mut end as *mut u32) as isize,
        );
        assert_eq!((start, end), (4, 12));
    }
}

#[test]
fn session_directory_native_switches_without_stale_paths_and_ignores_older_metadata() {
    let mut f = fixture();
    f.state.open("a".into());
    wait_open(&mut f.state);
    assert_eq!(read_control(f.state.control(DIRECTORY)), long_directory());
    f.state.open("a".into()); // Its late reply must not replace B's directory.
    f.state.open("b".into());
    assert_eq!(
        read_control(f.state.control(DIRECTORY)),
        "正在读取工作目录…"
    );
    wait_open(&mut f.state);
    assert_eq!(read_control(f.state.control(DIRECTORY)), "D:/另一个项目");
    f.state.history(
        serde_json::from_value(json!({
            "messages":[],"session":{"workingDirectory":"C:/stale-history"}
        }))
        .unwrap(),
        true,
    );
    assert_eq!(read_control(f.state.control(DIRECTORY)), "D:/另一个项目");
    f.state.open("missing".into());
    wait_open(&mut f.state);
    assert_eq!(read_control(f.state.control(DIRECTORY)), "未获取到工作目录");
    f.state.open("error".into());
    wait_open(&mut f.state);
    assert_eq!(read_control(f.state.control(DIRECTORY)), "未获取到工作目录");
    assert_eq!(read_control(f.state.control(STATUS)), "open denied");
}
#[test]
fn session_native_delete_gate_uses_interaction_not_list_status() {
    let mut f = fixture();
    for status in ["running", "cancelling"] {
        f.state.interactions.status = status.into();
        assert!(f.state.can_manage(false), "rename is allowed during run");
        assert!(!f.state.can_manage(true));
    }
    for status in ["idle", "failed", "waiting_approval", "unknown", ""] {
        f.state.interactions.status = status.into();
        assert!(f.state.can_manage(true));
    }
    let ticket = f.state.attachments.pending.begin("a");
    assert!(!f.state.can_manage(true));
    drop(ticket);
    let send = f.state.requests.begin(RequestKind::Send);
    assert!(!f.state.can_manage(false));
    assert!(!f.state.can_manage(true));
    assert!(f.state.requests.finish(send));
    assert!(f.state.can_manage(true));
    // UI enablement is the same production gate.
    f.state.sync_controls();
    unsafe {
        assert_ne!(
            windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(
                f.state.control(DELETE)
            ),
            0
        );
    }
}

#[test]
fn session_native_deleted_worker_cleanup_and_other_session_drafts_survive() {
    use crate::attachments::{
        lifecycle::{OwnedFile, Prepared},
        Attachment,
    };
    let mut f = fixture();
    input(&f.state, "A unchanged");
    let dir = std::env::temp_dir().join(format!("miniq-session-owned-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("late.png");
    std::fs::write(&path, b"owned").unwrap();
    let user = dir.join("user.txt");
    std::fs::write(&user, b"never delete user files").unwrap();
    let attachment = Attachment {
        path: user.to_str().unwrap().into(),
        name: "user.txt".into(),
        mime_type: None,
    };
    f.state
        .attachments
        .drafts
        .add("a".into(), vec![attachment.clone()]);
    f.state.attachments.drafts.add("b".into(), vec![attachment]);
    let request = f.state.requests.begin(RequestKind::Older);
    f.state
        .event(json!({"type":"session_deleted","sessionId":"b"}));
    assert_eq!(f.state.model.active_session.as_deref(), Some("a"));
    assert_eq!(read_control(f.state.control(EDITOR)), "A unchanged");
    assert!(
        f.state.requests.finish(request),
        "unrelated history remains valid"
    );
    assert_eq!(f.state.attachments.drafts.items("a").len(), 1);
    assert!(f.state.attachments.drafts.items("b").is_empty());
    assert!(user.exists());
    f.state
        .complete_draft(
            "b".into(),
            Ok(Prepared {
                attachments: vec![Attachment {
                    path: path.to_str().unwrap().into(),
                    name: "late.png".into(),
                    mime_type: None,
                }],
                owned: vec![OwnedFile::new(path.clone())],
            }),
        )
        .unwrap();
    assert!(
        !path.exists(),
        "dropping stale Prepared cleans generated files"
    );
    assert!(f.state.attachments.drafts.items("b").is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}
