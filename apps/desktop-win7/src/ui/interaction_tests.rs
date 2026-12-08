use super::*;
use crate::{
    connection::LocalDaemonEndpoint,
    controller::{self, Command, Notice},
    interaction::{Pending, SessionInteraction},
    rpc::RpcClient,
};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio_tungstenite::tungstenite::Message;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;

#[test]
fn interaction_long_error_is_complete_in_scrollable_details_and_draft_survives() {
    let mut window = InteractionWindow::new(null_mut()).unwrap();
    let mut model = SessionInteraction::default();
    model
        .pending
        .push(Pending::question(json!({"id":"q","options":["one"]})).unwrap());
    model.revision += 1;
    window.sync(&model, true);
    window.state.text(ANSWER, "保留用户输入");
    unsafe {
        crate::ui::text_edit::assert_select_all(window.state.control(ANSWER));
        crate::ui::text_edit::assert_select_all(window.state.control(DETAILS));
    }
    let key = model.pending[0].key.clone();
    let token = model.begin(0, &key).unwrap();
    window.sync(&model, true);
    let error = format!("{}\nERROR-END", "长错误详情".repeat(20000));
    model.finish(&token, Err(error.clone()));
    window.sync(&model, true);
    assert!(read(window.state.control(DETAILS)).contains(&error.replace('\n', "\r\n")));
    assert!(read(window.state.control(DETAILS)).contains("ERROR-END"));
    assert!(read(window.state.control(STATUS)).contains("完整错误"));
    assert_eq!(read(window.state.control(ANSWER)), "保留用户输入");
    let style = unsafe { GetWindowLongW(window.state.control(DETAILS), GWL_STYLE) } as u32;
    assert_ne!(style & WS_VSCROLL, 0);
    assert_ne!(style & WS_HSCROLL, 0);
    assert_ne!(style & ES_READONLY as u32, 0);
}

#[test]
fn native_controls_show_only_actions_relevant_to_selected_request() {
    let mut window = InteractionWindow::new(null_mut()).unwrap();
    assert_eq!(unsafe { IsWindowVisible(window.state.control(APPROVE)) }, 0);
    assert_eq!(unsafe { IsWindowVisible(window.state.control(SUBMIT)) }, 0);
    let mut model = SessionInteraction::default();
    model.pending.push(
        Pending::approval(json!({
            "approval":{"id":"a","riskLevel":"high","reason":"network_access"},
            "toolName":"web_fetch",
            "input":{"url":"https://example.com"}
        }))
        .unwrap(),
    );
    model.pending.push(
        Pending::question(json!({
            "id":"q","prompt":"请选择格式","options":["PDF","Word"]
        }))
        .unwrap(),
    );
    model.revision += 1;
    window.sync(&model, true);

    assert_eq!(read(window.state.control(APPROVE)), "允许本次操作");
    assert_eq!(read(window.state.control(REJECT)), "不允许");
    assert_ne!(unsafe { IsWindowVisible(window.state.control(APPROVE)) }, 0);
    assert_eq!(unsafe { IsWindowVisible(window.state.control(SUBMIT)) }, 0);
    assert!(read(window.state.control(DETAILS)).contains("访问并读取网页"));
    assert!(read(window.state.control(STATUS)).contains("只允许上方这一项请求"));

    unsafe {
        SendMessageW(window.state.control(REQUESTS), LB_SETCURSEL, 1, 0);
        SendMessageW(
            window.hwnd,
            WM_COMMAND,
            REQUESTS | ((LBN_SELCHANGE as usize) << 16),
            window.state.control(REQUESTS) as isize,
        );
    }
    assert_eq!(read(window.state.control(SUBMIT)), "提交上述答案");
    assert_eq!(unsafe { IsWindowVisible(window.state.control(APPROVE)) }, 0);
    assert_ne!(unsafe { IsWindowVisible(window.state.control(SUBMIT)) }, 0);
    assert!(read(window.state.control(DETAILS)).contains("问题：请选择格式"));
    assert!(read(window.state.control(STATUS)).contains("发给智能助手"));
}

#[test]
fn native_controls_resolve_over_local_websocket_and_retry() {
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
            let mut attempts = 0;
            while let Some(Ok(Message::Text(text))) = socket.next().await {
                let request: Value = serde_json::from_str(&text).unwrap();
                let result = match request["method"].as_str().unwrap() {
                    "session.list" => json!({"sessions":[]}),
                    "session.open" => json!({"session":{"id":"s"},"approvals":[{"approval":{"id":"a"}}],"questions":[{"id":"q"}]}),
                    "approval.resolve" => {
                        attempts += 1;
                        assert_eq!(
                            request["params"],
                            json!({"approvalId":"a","decision":if attempts == 1 { "approve" } else { "reject" }})
                        );
                        if attempts == 1 {
                            socket
                                .send(Message::Text(
                                    json!({"jsonrpc":"2.0","id":request["id"],
                                "error":{"code":-32603,"message":"retry test"}})
                                    .to_string()
                                    .into(),
                                ))
                                .await
                                .unwrap();
                            continue;
                        }
                        json!({"resolved":true})
                    }
                    "question.resolve" => {
                        assert_eq!(
                            request["params"],
                            json!({"questionId":"q","answer":"one\ntwo\nextra"})
                        );
                        json!({"resolved":true})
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
    let bridge = controller::start(client, runtime.handle());
    let mut window = InteractionWindow::new(null_mut()).unwrap();
    let mut model = SessionInteraction::default();
    model.reset(5);
    model.pending.push(
        Pending::approval(json!({"approval":{"id":"a","reason":"risk"},"input":{"x":1}})).unwrap(),
    );
    model.pending.push(
        Pending::question(json!({"id":"q","options":["one","two"],"multiSelect":true})).unwrap(),
    );
    model.revision += 1;
    window.sync(&model, true);
    assert!(read(window.state.control(DETAILS)).contains("risk"));
    for attempt in 0..3 {
        if attempt == 2 {
            unsafe {
                SendMessageW(window.state.control(OPTIONS), LB_SETSEL, 1, 0);
                SendMessageW(window.state.control(OPTIONS), LB_SETSEL, 1, 1);
                SetWindowTextW(window.state.control(ANSWER), wide("extra").as_ptr());
            }
        }
        let button = match attempt {
            0 => APPROVE,
            1 => REJECT,
            _ => SUBMIT,
        };
        unsafe {
            SendMessageW(window.hwnd, WM_COMMAND, button, 0);
            SendMessageW(window.hwnd, WM_COMMAND, button, 0);
        }
        let action = window.actions.try_recv().unwrap();
        assert!(
            window.actions.try_recv().is_err(),
            "duplicate native click must not send twice"
        );
        let token = model.begin(action.generation, &action.key).unwrap();
        bridge
            .commands
            .send(Command::Resolve {
                token,
                session_id: "s".into(),
                answer: action.answer,
            })
            .unwrap();
        loop {
            match bridge
                .notices
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap()
            {
                Notice::Resolved { token, result, .. } => {
                    model.finish(&token, result);
                    break;
                }
                Notice::Sessions(..) => {}
                _ => panic!("unexpected notice"),
            }
        }
        window.sync(&model, true);
        if attempt == 0 {
            assert!(read(window.state.control(STATUS)).contains("完整错误"));
            assert!(read(window.state.control(DETAILS)).contains("retry test"));
            for button in [APPROVE, REJECT] {
                assert_ne!(unsafe { IsWindowEnabled(window.state.control(button)) }, 0);
            }
        }
    }
    assert!(model.pending.is_empty());
    unsafe {
        SendMessageW(window.hwnd, WM_CLOSE, 0, 0);
        assert_eq!(IsWindowVisible(window.hwnd), 0);
    }
    drop(window);
    drop(bridge);
    server.abort();
}

#[test]
fn native_allow_and_deny_disable_each_other_and_remove_an_unavailable_request() {
    for button in [APPROVE, REJECT] {
        let mut window = InteractionWindow::new(null_mut()).unwrap();
        let mut model = SessionInteraction::default();
        model
            .pending
            .push(Pending::approval(json!({"approval":{"id":"a"}})).unwrap());
        model.revision += 1;
        window.sync(&model, true);
        unsafe {
            SendMessageW(window.hwnd, WM_COMMAND, button, 0);
            SendMessageW(window.hwnd, WM_COMMAND, APPROVE, 0);
            SendMessageW(window.hwnd, WM_COMMAND, REJECT, 0);
        }
        let action = window.actions.try_recv().unwrap();
        assert_eq!(
            action.answer,
            if button == APPROVE {
                "approve"
            } else {
                "reject"
            }
        );
        assert!(window.actions.try_recv().is_err());
        for id in [APPROVE, REJECT] {
            assert_eq!(unsafe { IsWindowEnabled(window.state.control(id)) }, 0);
        }
        let token = model.begin(action.generation, &action.key).unwrap();
        model.finish(
            &token,
            Ok(crate::interaction::ResolutionOutcome::Unavailable),
        );
        window.sync(&model, true);
        assert!(read(window.state.control(STATUS)).contains("已失效或已处理"));
        assert!(read(window.state.control(DETAILS)).contains("没有待处理请求"));
        for id in [APPROVE, REJECT] {
            assert_eq!(unsafe { IsWindowEnabled(window.state.control(id)) }, 0);
            unsafe {
                SendMessageW(window.hwnd, WM_COMMAND, id, 0);
            }
        }
        assert!(window.actions.try_recv().is_err());
    }
}
