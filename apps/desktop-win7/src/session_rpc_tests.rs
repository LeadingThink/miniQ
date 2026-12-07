use super::*;
use crate::{
    connection::LocalDaemonEndpoint,
    sessions::{Change, Sessions},
};
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message;

async fn next(bridge: &Bridge) -> Notice {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            if let Ok(notice) = bridge.notices.try_recv() {
                return notice;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap()
}
#[tokio::test]
async fn session_rpc_exact_wire_errors_bad_responses_and_retry() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = LocalDaemonEndpoint {
        port: listener.local_addr().unwrap().port(),
        token: "test".into(),
    };
    let title = "  完整Unicode🦀e\u{301}  ".repeat(500);
    let expected = title.trim().to_owned();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        let mut count = 0;
        while let Some(Ok(Message::Text(text))) = socket.next().await {
            let request: Value = serde_json::from_str(&text).unwrap();
            let method = request["method"].as_str().unwrap();
            let mut response = json!({"jsonrpc":"2.0","id":request["id"]});
            if method == "session.list" {
                response["result"] = json!({"sessions":[]});
            } else {
                count += 1;
                if count <= 5 {
                    assert_eq!(method, "session.rename");
                    assert_eq!(request["params"], json!({"sessionId":"a","title":expected}));
                } else {
                    assert_eq!(method, "session.delete");
                    assert_eq!(request["params"], json!({"sessionId":"b"}));
                }
                if count == 1 || count == 6 {
                    response["error"] = json!({"code":-32603,"message":"authoritative denial"});
                } else {
                    response["result"] = match count {
                        2 => json!({"id":"wrong","title":expected}),
                        3 => json!({"id":"a","title":12}),
                        4 => json!({"id":"a","title":format!(" {expected} ")}),
                        // The real daemon trims before returning its title.
                        5 => {
                            json!({"id":"a","title":request["params"]["title"].as_str().unwrap().trim()})
                        }
                        7 => json!({"deleted":"true"}),
                        8 => json!({"deleted":false}),
                        _ => json!({"deleted":true}),
                    };
                }
            }
            socket
                .send(Message::Text(response.to_string().into()))
                .await
                .unwrap();
        }
    });
    let client = RpcClient::connect(&endpoint).await.unwrap();
    let bridge = start(client, &Handle::current());
    assert!(matches!(next(&bridge).await, Notice::Sessions(0, _)));
    let mut sessions = Sessions::default();
    for attempt in 1..=9 {
        let operation = sessions
            .begin(
                if attempt <= 5 { "a" } else { "b" }.into(),
                if attempt <= 5 {
                    Change::Rename(title.clone())
                } else {
                    Change::Delete
                },
            )
            .unwrap();
        bridge
            .commands
            .send(Command::Manage(operation.clone()))
            .unwrap();
        match next(&bridge).await {
            Notice::Managed {
                operation: returned,
                result,
            } => {
                assert_eq!(returned, operation);
                assert_eq!(result.is_ok(), attempt == 5 || attempt == 9);
                if attempt == 1 || attempt == 6 {
                    assert!(result.unwrap_err().contains("authoritative denial"));
                }
            }
            _ => panic!("expected captured operation result"),
        }
        assert!(sessions.finish(&operation));
    }
    drop(bridge);
    server.abort();
}

#[tokio::test]
async fn session_rpc_open_preserves_the_full_authoritative_working_directory() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = LocalDaemonEndpoint {
        port: listener.local_addr().unwrap().port(),
        token: "test".into(),
    };
    let directory = format!("C:\\用户\\{}\\目录🦀 ", "很长的路径\\".repeat(100));
    let expected = directory.clone();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        while let Some(Ok(Message::Text(text))) = socket.next().await {
            let request: Value = serde_json::from_str(&text).unwrap();
            let result = match request["method"].as_str().unwrap() {
                "session.list" => json!({"sessions":[]}),
                "session.open" => {
                    assert_eq!(
                        request["params"],
                        json!({
                            "sessionId":"a","limit":100,"includePayloads":true
                        })
                    );
                    json!({"messages":[],"session":{"id":"a","workingDirectory":expected}})
                }
                method => panic!("unexpected {method}"),
            };
            socket
                .send(Message::Text(
                    json!({
                        "jsonrpc":"2.0","id":request["id"],"result":result
                    })
                    .to_string()
                    .into(),
                ))
                .await
                .unwrap();
        }
    });
    let client = RpcClient::connect(&endpoint).await.unwrap();
    let bridge = start(client, &Handle::current());
    assert!(matches!(next(&bridge).await, Notice::Sessions(0, _)));
    let request = Request {
        generation: 1,
        id: 1,
        kind: RequestKind::Open,
    };
    bridge
        .commands
        .send(Command::Open {
            request,
            session_id: "a".into(),
        })
        .unwrap();
    match next(&bridge).await {
        Notice::History {
            request: returned,
            session_id,
            page,
            older,
        } => {
            assert_eq!(returned, request);
            assert_eq!(session_id, "a");
            assert!(!older);
            assert_eq!(page.session["workingDirectory"], directory);
        }
        _ => panic!("expected session.open snapshot"),
    }
    server.abort();
}
