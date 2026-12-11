use super::*;
use crate::{
    connection::LocalDaemonEndpoint,
    interaction::{Key, Resolution},
};
use futures_util::{SinkExt, StreamExt};
use std::time::Duration;
use tokio_tungstenite::tungstenite::Message;

async fn next(bridge: &Bridge) -> Notice {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            match bridge.notices.try_recv() {
                Ok(notice) => return notice,
                Err(std::sync::mpsc::TryRecvError::Empty) => tokio::task::yield_now().await,
                Err(error) => panic!("notice channel closed: {error}"),
            }
        }
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn interaction_rpc_bypasses_slow_history_and_preserves_contracts() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = LocalDaemonEndpoint {
        port: listener.local_addr().unwrap().port(),
        token: "test".into(),
    };
    let (opened, open_received) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        let mut open_id = None;
        let mut opened = Some(opened);
        let mut sends = 0;
        while let Some(Ok(Message::Text(text))) = socket.next().await {
            let request: Value = serde_json::from_str(&text).unwrap();
            let result = match request["method"].as_str().unwrap() {
                "session.list" => json!({"sessions":[]}),
                "session.open" => {
                    assert_eq!(
                        request["params"],
                        json!({"sessionId":"s","limit":100,"includePayloads":true})
                    );
                    open_id = Some(request["id"].clone());
                    opened.take().unwrap().send(()).unwrap();
                    continue;
                }
                "approval.resolve" => {
                    assert!(open_id.is_some(), "open must be outstanding, not completed");
                    assert_eq!(
                        request["params"],
                        json!({"approvalId":"a","decision":"reject"})
                    );
                    socket
                        .send(Message::Text(
                            json!({"type":"approval_resolved","sessionId":"s",
                        "approval":{"id":"a"},"eventCursor":{"sequence":22}})
                            .to_string()
                            .into(),
                        ))
                        .await
                        .unwrap();
                    json!({"resolved":true})
                }
                "session.sendMessage" => {
                    sends += 1;
                    assert_eq!(
                        request["params"],
                        json!({"sessionId":"s","message":{"role":"user","content":"hello","attachments":[]}})
                    );
                    if sends == 1 {
                        json!({"queued":{"id":"queued","sessionId":"s","content":"hello","position":0}})
                    } else {
                        json!({"message":{"id":"started","role":"user","content":"hello"}})
                    }
                }
                other => panic!("unexpected method {other}"),
            };
            socket
                .send(Message::Text(
                    json!({"jsonrpc":"2.0","id":request["id"],"result":result})
                        .to_string()
                        .into(),
                ))
                .await
                .unwrap();
            if request["method"] == "approval.resolve" {
                let result = json!({"session":{"id":"s","status":"waiting_approval"},"messages":[],"nextCursor":null,
                    "eventCursor":{"sequence":21}, "approvals":[{"approval":{"id":"a","reason":"review","riskLevel":"high"},"input":{"command":"test"},"toolName":"shell"}],
                    "questions":[{"id":"q","prompt":"pick","options":["one","two"],"multiSelect":false}],
                    "queue":[{"id":"old","content":"pending","position":0}]});
                socket
                    .send(Message::Text(
                        json!({"jsonrpc":"2.0","id":open_id.take().unwrap(),"result":result})
                            .to_string()
                            .into(),
                    ))
                    .await
                    .unwrap();
            }
        }
    });
    let client = RpcClient::connect(&endpoint).await.unwrap();
    let bridge = start(client, &Handle::current());
    assert!(matches!(next(&bridge).await, Notice::Sessions(..)));
    let request = Request {
        generation: 1,
        id: 1,
        kind: RequestKind::Open,
    };
    bridge
        .commands
        .send(Command::Open {
            request,
            session_id: "s".into(),
        })
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), open_received)
        .await
        .unwrap()
        .unwrap();
    let token = Resolution {
        generation: 1,
        attempt: 1,
        key: Key {
            question: false,
            id: "a".into(),
        },
    };
    bridge
        .commands
        .send(Command::Resolve {
            token: token.clone(),
            session_id: "s".into(),
            answer: "reject".into(),
        })
        .unwrap();
    let mut model = crate::interaction::SessionInteraction::default();
    model.reset(1);
    let mut events = Vec::new();
    let mut resolved = false;
    let mut history = false;
    while !history || !resolved || events.is_empty() {
        match next(&bridge).await {
            Notice::Event(event) => events.push(event),
            Notice::Resolved {
                token: returned,
                result,
                ..
            } => {
                assert_eq!(returned, token);
                result.unwrap();
                resolved = true;
            }
            Notice::History {
                request: returned,
                page,
                ..
            } => {
                assert_eq!(returned, request);
                assert_eq!(page.questions[0]["options"], json!(["one", "two"]));
                model.restore(&page);
                history = true;
            }
            _ => panic!("unexpected notice"),
        }
    }
    for event in events {
        model.event(&event);
    }
    assert_eq!(
        model.pending.len(),
        1,
        "resolved event must remove approval restored from older snapshot"
    );
    for (id, queued) in [(2, true), (3, false)] {
        let request = Request {
            generation: 1,
            id,
            kind: RequestKind::Send,
        };
        bridge
            .commands
            .send(Command::Send {
                request,
                session_id: "s".into(),
                text: "hello".into(),
                attachments: vec![],
                attachment_ids: vec![],
            })
            .unwrap();
        match next(&bridge).await {
            Notice::Sent {
                request: returned,
                outcome,
                ..
            } => {
                assert_eq!(returned, request);
                assert_eq!(matches!(outcome, SendOutcome::Queued(_)), queued);
            }
            _ => panic!("expected send outcome"),
        }
    }
    drop(bridge);
    server.abort();
}

#[tokio::test]
async fn cancel_rpc_targets_one_session_and_requires_boolean_confirmation() {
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
            let result = match request["method"].as_str().unwrap() {
                "session.list" => json!({"sessions":[]}),
                "session.cancel" => {
                    assert_eq!(request["params"], json!({"sessionId":"active-session"}));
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
    let client = RpcClient::connect(&endpoint).await.unwrap();
    let bridge = start(client, &Handle::current());
    assert!(matches!(next(&bridge).await, Notice::Sessions(..)));
    let request = Request {
        generation: 4,
        id: 8,
        kind: RequestKind::Cancel,
    };
    bridge
        .commands
        .send(Command::Cancel {
            request,
            session_id: "active-session".into(),
        })
        .unwrap();
    match next(&bridge).await {
        Notice::Cancelled {
            request: returned,
            session_id,
            cancelled,
        } => {
            assert_eq!(returned, request);
            assert_eq!(session_id, "active-session");
            assert!(cancelled);
        }
        _ => panic!("expected cancellation result"),
    }
    drop(bridge);
    server.abort();
}
