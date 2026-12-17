use super::*;
use crate::ui::theme::{Palette, ThemeMode};
use crate::{connection::LocalDaemonEndpoint, controller::RequestKind};
use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use std::{
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use tokio_tungstenite::tungstenite::Message;
use windows_sys::Win32::Foundation::{LPARAM, RECT, WPARAM};

fn point_lparam(x: i32, y: i32) -> LPARAM {
    ((y as u16 as usize) << 16 | x as u16 as usize) as LPARAM
}

#[test]
fn chat_view_routes_wheel_from_focused_editor_and_drags_wide_thumb_target() {
    unsafe {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetCapture;

        let parent = CreateWindowExW(
            0,
            wide("STATIC").as_ptr(),
            wide("").as_ptr(),
            WS_OVERLAPPEDWINDOW,
            40,
            40,
            500,
            400,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        );
        assert!(!parent.is_null());
        let editor = CreateWindowExW(
            0,
            wide("EDIT").as_ptr(),
            wide("").as_ptr(),
            WS_CHILD | WS_VISIBLE,
            10,
            300,
            300,
            40,
            parent,
            null_mut(),
            null_mut(),
            null(),
        );
        let chat = crate::ui::chat_view::create(
            parent,
            MESSAGES,
            Palette::for_mode(ThemeMode::Light),
            96,
            false,
        );
        assert!(!editor.is_null() && !chat.is_null());
        MoveWindow(chat, 10, 10, 300, 240, 1);
        crate::ui::chat_view::test_set_scroll_state(
            chat,
            100,
            1000,
            200,
            RECT {
                left: 287,
                top: 20,
                right: 294,
                bottom: 60,
            },
        );

        let mut screen: RECT = std::mem::zeroed();
        assert_ne!(GetWindowRect(chat, &mut screen), 0);
        let wheel = MSG {
            hwnd: editor,
            message: WM_MOUSEWHEEL,
            wParam: ((-120i16 as u16 as usize) << 16) as WPARAM,
            lParam: point_lparam(screen.left + 100, screen.top + 100),
            time: 0,
            pt: std::mem::zeroed(),
        };
        assert!(appearance::route_chat_wheel(&wheel, chat));
        let (after_wheel, max_scroll, hit) = crate::ui::chat_view::test_scroll_state(chat);
        assert!(after_wheel > 100 && max_scroll == 800);

        let drag_x = hit.left + 2;
        assert!(drag_x < 287, "test must start left of the visible thumb");
        SendMessageW(chat, WM_LBUTTONDOWN, 0, point_lparam(drag_x, 30));
        assert_eq!(GetCapture(), chat);
        SendMessageW(chat, WM_MOUSEMOVE, 0, point_lparam(drag_x, 150));
        let (after_drag, _, _) = crate::ui::chat_view::test_scroll_state(chat);
        assert!(after_drag > after_wheel);
        SendMessageW(chat, WM_LBUTTONUP, 0, point_lparam(drag_x, 150));
        assert!(GetCapture().is_null());

        DestroyWindow(parent);
    }
}

#[test]
fn interaction_native_send_receipt_survives_refresh_and_preserves_input() {
    for (success, edited) in [(true, false), (true, true), (false, false)] {
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let (release, mut gate) = tokio::sync::mpsc::unbounded_channel::<()>();
        let (client, server) = runtime.block_on(async {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let endpoint = LocalDaemonEndpoint {
                port: listener.local_addr().unwrap().port(),
                token: "test".into(),
            };
            let server = tokio::spawn(async move {
                let (stream, _) = listener.accept().await.unwrap();
                let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
                while let Some(Ok(Message::Text(text))) = socket.next().await {
                    let request: Value = serde_json::from_str(&text).unwrap();
                    let mut response = json!({"jsonrpc":"2.0","id":request["id"]});
                    response["result"] = match request["method"].as_str().unwrap() {
                        "session.list" => json!({"sessions":[]}),
                        "settings.get" | "session.modelGet" => json!({}),
                        "session.approval.get" => json!({"effective":"auto"}),
                        "session.open" => {
                            json!({"messages":[],"session":{"id":"a","status":"idle"}})
                        }
                        "session.sendMessage" => {
                            assert_eq!(request["params"]["sessionId"], "a");
                            gate.recv().await.unwrap();
                            if success {
                                json!({"message":{"id":"m","role":"user","content":"original"}})
                            } else {
                                response["error"] = json!({"code":-32603,"message":"send failed"});
                                json!(null)
                            }
                        }
                        method => panic!("unexpected {method}"),
                    };
                    if response.get("error").is_some() {
                        response.as_object_mut().unwrap().remove("result");
                    }
                    socket
                        .send(Message::Text(response.to_string().into()))
                        .await
                        .unwrap();
                }
            });
            (RpcClient::connect(&endpoint).await.unwrap(), server)
        });
        let mut state = Window {
            bridge: crate::controller::start(client.clone(), runtime.handle()),
            settings_snapshot: SettingsSnapshot::start(client.clone(), runtime.handle()),
            client,
            runtime: runtime.handle().clone(),
            appearance: unsafe { Appearance::new() },
            model: ChatViewModel::default(),
            controls: Vec::new(),
            streaming: String::new(),
            cursor: None,
            sending: false,
            pending_events: Vec::new(),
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
        };
        state.model.active_session = Some("a".into());
        let hwnd = unsafe {
            CreateWindowExW(
                0,
                wide("STATIC").as_ptr(),
                wide("").as_ptr(),
                WS_OVERLAPPEDWINDOW,
                0,
                0,
                1100,
                760,
                null_mut(),
                null_mut(),
                null_mut(),
                null(),
            )
        };
        assert!(!hwnd.is_null());
        assert!(unsafe { create_controls(hwnd, &mut state) });
        state.model.messages = vec![
            json!({"id":"empty","role":"assistant","content":""}),
            json!({"id":"answer","role":"assistant","content":"安装已开始。"}),
        ];
        state.render();
        let transcript = state.transcript_text();
        assert_eq!(transcript, "【助手】\r\n安装已开始。\r\n\r\n");
        assert!(!transcript.contains("【助手】\r\n\r\n"));
        let initial_mode = state.appearance.mode;
        state.toggle_theme(hwnd);
        assert_eq!(state.appearance.mode, initial_mode.toggle());
        state.toggle_theme(hwnd);
        assert_eq!(state.appearance.mode, initial_mode);
        state.model.messages.clear();
        unsafe {
            SetWindowTextW(state.control(EDITOR), wide("original").as_ptr());
            crate::ui::text_edit::assert_select_all(state.control(EDITOR));
        }
        // Queued paste and worker preparation both gate SEND without consuming input.
        let queued = state.attachments.pending.begin("a");
        let preparing = state.attachments.pending.begin("a");
        for ticket in [queued, preparing] {
            state.sync_controls();
            assert_eq!(
                unsafe {
                    windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled(
                        state.control(SEND),
                    )
                },
                0
            );
            command(hwnd, &mut state, SEND);
            assert!(!state.sending);
            assert!(state.requests.send.is_none());
            assert_eq!(read_control(state.control(EDITOR)), "original");
            drop(ticket);
        }
        assert!(!state.attachments.pending.busy("a"));
        let request = state.requests.begin(RequestKind::Send);
        let attachment = crate::attachments::Attachment {
            path: "C:/original.png".into(),
            name: "original.png".into(),
            mime_type: None,
        };
        state
            .attachments
            .drafts
            .add("a".into(), vec![attachment.clone()]);
        let (attachment_ids, attachments) = state.attachments.drafts.snapshot("a");
        state.sending = true;
        state.interactions.begin_send();
        state.command(Command::Send {
            request,
            session_id: "a".into(),
            text: "original".into(),
            attachments,
            attachment_ids,
        });
        state.attachments.drafts.add("a".into(), vec![attachment]);
        state.sync_controls();
        unsafe {
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
            assert_eq!(IsWindowEnabled(state.control(SESSIONS)), 0);
            assert_eq!(IsWindowEnabled(state.control(NEW)), 0);
        }
        command(
            hwnd,
            &mut state,
            SESSIONS | ((LBN_SELCHANGE as usize) << 16),
        );
        command(hwnd, &mut state, NEW);
        assert_eq!(state.model.active_session.as_deref(), Some("a"));
        // Programmatic resync must not discard Send or start loading before receipt.
        state.open("a".into());
        assert_eq!(state.requests.send, Some(request));
        assert!(!state.loading);
        if edited {
            unsafe {
                SetWindowTextW(state.control(EDITOR), wide("new draft").as_ptr());
            }
        }
        release.send(()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while state.sending || state.loading || state.requests.generation == 0 {
            assert!(Instant::now() < deadline, "receipt or snapshot deadlocked");
            state.drain();
            std::thread::yield_now();
        }
        assert!(state.requests.send.is_none());
        assert_eq!(
            state.attachments.drafts.items("a").len(),
            if success { 1 } else { 2 }
        );
        assert!(state.requests.can_navigate());
        assert_eq!(
            read_control(state.control(EDITOR)),
            if edited {
                "new draft"
            } else if success {
                ""
            } else {
                "original"
            }
        );
        unsafe {
            DestroyWindow(hwnd);
        }
        drop(state);
        server.abort();
    }
}

#[test]
fn native_stop_button_cancels_the_active_session_and_prevents_reentry() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (client, server) = runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = LocalDaemonEndpoint {
            port: listener.local_addr().unwrap().port(),
            token: "test".into(),
        };
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            let mut cancellations = 0;
            while let Some(Ok(Message::Text(text))) = socket.next().await {
                let request: Value = serde_json::from_str(&text).unwrap();
                let result = match request["method"].as_str().unwrap() {
                    "session.list" => json!({"sessions":[]}),
                    "settings.get" | "session.modelGet" => json!({}),
                    "session.cancel" => {
                        cancellations += 1;
                        assert_eq!(cancellations, 1, "stop must reject reentry");
                        assert_eq!(request["params"], json!({"sessionId":"active"}));
                        json!({"cancelled":true})
                    }
                    method => panic!("unexpected method {method}"),
                };
                socket
                    .send(Message::Text(
                        json!({"jsonrpc":"2.0","id":request["id"],"result":result})
                            .to_string()
                            .into(),
                    ))
                    .await
                    .unwrap();
            }
        });
        (RpcClient::connect(&endpoint).await.unwrap(), server)
    });
    let mut state = Window {
        bridge: crate::controller::start(client.clone(), runtime.handle()),
        settings_snapshot: SettingsSnapshot::start(client.clone(), runtime.handle()),
        client,
        runtime: runtime.handle().clone(),
        appearance: unsafe { Appearance::new() },
        model: ChatViewModel::default(),
        controls: Vec::new(),
        streaming: String::new(),
        cursor: None,
        sending: false,
        pending_events: Vec::new(),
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
    };
    state.model.active_session = Some("active".into());
    state.interactions.status = "running".into();
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            wide("STATIC").as_ptr(),
            wide("").as_ptr(),
            WS_OVERLAPPEDWINDOW,
            0,
            0,
            1100,
            760,
            null_mut(),
            null_mut(),
            null_mut(),
            null(),
        )
    };
    assert!(!hwnd.is_null());
    assert!(unsafe { create_controls(hwnd, &mut state) });
    state.sync_controls();
    unsafe {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
        assert_ne!(IsWindowEnabled(state.control(STOP)), 0);
    }
    command(hwnd, &mut state, STOP);
    assert!(state.requests.cancel.is_some());
    state.sync_controls();
    unsafe {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
        assert_eq!(IsWindowEnabled(state.control(STOP)), 0);
    }
    command(hwnd, &mut state, STOP);

    let deadline = Instant::now() + Duration::from_secs(5);
    while state.requests.cancel.is_some() {
        assert!(Instant::now() < deadline, "cancellation RPC did not finish");
        state.drain();
        std::thread::yield_now();
    }
    state.sync_controls();
    assert_eq!(state.interactions.status, "idle");
    assert_eq!(read_control(state.control(STATUS)), "已终止当前对话");
    unsafe {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
        assert_eq!(IsWindowEnabled(state.control(STOP)), 0);
        DestroyWindow(hwnd);
    }
    drop(state);
    server.abort();
}
