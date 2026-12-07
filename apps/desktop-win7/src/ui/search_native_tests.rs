use super::*;
use crate::connection::LocalDaemonEndpoint;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use tokio_tungstenite::tungstenite::Message;

fn full_content() -> String {
    format!("{}最后一行🦀", "匹配正文\n".repeat(10_000))
}
struct Fixture {
    window: SearchWindow,
    server: JoinHandle<()>,
    _runtime: tokio::runtime::Runtime,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.server.abort();
    }
}
fn fixture() -> Fixture {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (client, server) = runtime.block_on(async {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = LocalDaemonEndpoint { port: listener.local_addr().unwrap().port(), token: "test".into() };
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            let mut failed = false;
            while let Some(Ok(Message::Text(text))) = socket.next().await {
                let request: Value = serde_json::from_str(&text).unwrap();
                assert_eq!(request["method"], "session.search");
                let p = &request["params"];
                let mut response = json!({"jsonrpc":"2.0","id":request["id"]});
                if p["before"].is_object() && !failed {
                    failed = true;
                    response["error"] = json!({"code":-32603,"message":"page failed"});
                } else {
                    let first = p["before"].is_null();
                    response["result"] = json!({"matches":[{
                        "id":if first { "m-a" } else { "m-b" },
                        "sessionId":if first { "session-a" } else { "session-b" },
                        "sessionTitle":if first { "第一个项目" } else { "另一个项目" },
                        "role":"user","createdAt":"2026-12-07","content":full_content()
                    }],"nextCursor":if first { json!({"at":"2026-12-07","id":"m-a"}) } else { Value::Null }});
                }
                socket.send(Message::Text(response.to_string().into())).await.unwrap();
            }
        });
        (RpcClient::connect(&endpoint).await.unwrap(), server)
    });
    let window = SearchWindow::new(null_mut(), client, runtime.handle().clone()).unwrap();
    Fixture {
        window,
        server,
        _runtime: runtime,
    }
}
fn wait(window: &mut SearchWindow) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while window.state.search.pending.is_some() {
        assert!(Instant::now() < deadline, "search RPC did not finish");
        window.sync(true, true);
        std::thread::yield_now();
    }
}
fn click(window: &SearchWindow, id: usize) {
    unsafe {
        SendMessageW(window.state.control(id), BM_CLICK, 0, 0);
    }
}
fn select(window: &SearchWindow, index: usize) {
    unsafe {
        SendMessageW(window.state.control(RESULTS), LB_SETCURSEL, index, 0);
        SendMessageW(
            window.hwnd,
            WM_COMMAND,
            RESULTS | ((LBN_SELCHANGE as usize) << 16),
            0,
        );
    }
}

#[test]
fn search_native_queries_pages_shows_full_text_and_opens_selected_session() {
    let mut f = fixture();
    unsafe {
        SetWindowTextW(f.window.state.control(QUERY), wide("匹配").as_ptr());
    }
    click(&f.window, FIND);
    wait(&mut f.window);
    assert_eq!(f.window.state.search.hits.len(), 1);
    select(&f.window, 0);
    let detail = read(f.window.state.control(DETAIL));
    assert!(detail.contains(&full_content().replace('\n', "\r\n")));
    unsafe {
        crate::ui::text_edit::assert_select_all(f.window.state.control(DETAIL));
    }
    click(&f.window, MORE);
    wait(&mut f.window);
    assert_eq!(f.window.state.search.hits.len(), 1);
    assert_eq!(read(f.window.state.control(DETAIL)), detail);
    assert!(read(f.window.state.control(STATUS)).contains("page failed"));
    click(&f.window, MORE);
    wait(&mut f.window);
    assert_eq!(f.window.state.search.hits.len(), 2);
    assert!(f.window.state.search.next.is_none());
    select(&f.window, 1);
    click(&f.window, OPEN);
    assert_eq!(f.window.actions.try_recv().unwrap(), "session-b");
    f.window.sync(true, false);
    click(&f.window, OPEN);
    assert!(f.window.actions.try_recv().is_err());
    f.window.sync(false, false);
    click(&f.window, FIND);
    assert!(f.window.state.search.pending.is_none());
    assert_eq!(f.window.state.search.hits.len(), 2);
}

#[test]
fn search_native_query_edits_clear_old_results_and_reject_late_responses() {
    let f = fixture();
    unsafe {
        SetWindowTextW(f.window.state.control(QUERY), wide("旧词").as_ptr());
    }
    click(&f.window, FIND);
    let old = f.window.state.search.pending.clone().unwrap();
    unsafe {
        SetWindowTextW(f.window.state.control(QUERY), wide("新词").as_ptr());
    }
    assert!(f.window.state.search.pending.is_none());
    assert!(f.window.state.search.hits.is_empty());
    assert!(f.window.state.task.is_none());
    assert_ne!(read(f.window.state.control(STATUS)), "正在搜索「旧词」…");
    f.window
        .state
        .sender
        .send((
            old,
            Ok(Page {
                matches: vec![],
                next_cursor: None,
            }),
        ))
        .unwrap();
    let mut f = f;
    f.window.sync(true, true);
    assert!(f.window.state.search.query.is_empty());
    assert!(f.window.state.search.hits.is_empty());
}
