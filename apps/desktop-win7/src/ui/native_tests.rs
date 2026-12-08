use super::*;
use crate::{connection::LocalDaemonEndpoint, controller::RequestKind};
use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use std::{
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use tokio_tungstenite::tungstenite::Message;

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
