use super::*;
use crate::{connection::LocalDaemonEndpoint, interaction::SessionInteraction};
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message;

async fn resolve_after_error(
    question: bool,
    answer: &str,
    snapshot_reply: Value,
) -> Result<ResolutionOutcome, String> {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = LocalDaemonEndpoint {
        port: listener.local_addr().unwrap().port(),
        token: "test".into(),
    };
    let key = Key {
        question,
        id: "a".into(),
    };
    let (method, params) = resolve_params(&key, answer).unwrap();
    let submit_error = if question {
        "question not found or already answered"
    } else {
        "approval not found or already resolved"
    };
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        for (expected_method, expected_params, reply) in [
            (
                method,
                params,
                json!({"error":{"code":-32602,"message":submit_error}}),
            ),
            (
                "session.open",
                json!({"sessionId":"s","limit":1,"includePayloads":false}),
                snapshot_reply,
            ),
        ] {
            let Message::Text(text) = socket.next().await.unwrap().unwrap() else {
                panic!("expected text")
            };
            let request: Value = serde_json::from_str(&text).unwrap();
            assert_eq!(request["method"], expected_method);
            assert_eq!(request["params"], expected_params);
            let mut response = json!({"jsonrpc":"2.0","id":request["id"]});
            response
                .as_object_mut()
                .unwrap()
                .extend(reply.as_object().unwrap().clone());
            socket
                .send(Message::Text(response.to_string().into()))
                .await
                .unwrap();
        }
        // A reconciliation must never resend an approval or a question answer.
        assert!(!matches!(socket.next().await, Some(Ok(Message::Text(_)))));
    });
    let client = RpcClient::connect(&endpoint).await.unwrap();
    let result = resolve(&client, "s", &key, answer).await;
    drop(client);
    tokio::time::timeout(std::time::Duration::from_secs(5), server)
        .await
        .unwrap()
        .unwrap();
    result
}

#[tokio::test]
async fn failed_allow_deny_and_answer_reconcile_only_the_target_request() {
    for (question, answer) in [(false, "approve"), (false, "reject"), (true, "answer")] {
        for still_pending in [false, true] {
            let mut page = json!({"session":{"id":"s"},"approvals":[{"approval":{"id":"other"}}],"questions":[{"id":"other"}]});
            if still_pending {
                if question {
                    page["questions"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!({"id":"a"}));
                } else {
                    page["approvals"]
                        .as_array_mut()
                        .unwrap()
                        .push(json!({"approval":{"id":"a"}}));
                }
            }
            let result = resolve_after_error(question, answer, json!({"result":page})).await;
            let mut model = SessionInteraction::default();
            model.pending.push(if question {
                crate::interaction::Pending::question(json!({"id":"a"})).unwrap()
            } else {
                crate::interaction::Pending::approval(json!({"approval":{"id":"a"}})).unwrap()
            });
            let key = model.pending[0].key.clone();
            let token = model.begin(0, &key).unwrap();
            assert!(model.begin(0, &key).is_none());
            if still_pending {
                assert_eq!(
                    result,
                    Err(if question {
                        "question not found or already answered".into()
                    } else {
                        "approval not found or already resolved".into()
                    })
                );
            } else {
                assert_eq!(result, Ok(ResolutionOutcome::Unavailable));
            }
            model.finish(&token, result);
            assert_eq!(model.pending.is_empty(), !still_pending);
            if still_pending {
                assert!(!model.pending[0].submitting);
                assert!(model.begin(0, &key).is_some());
            }
        }
    }
}

#[tokio::test]
async fn failed_or_invalid_reconciliation_preserves_the_request_and_both_errors() {
    for snapshot_reply in [
        json!({"error":{"code":-32603,"message":"snapshot unavailable"}}),
        json!({"result":{"session":{"id":"other"},"approvals":[],"questions":[]}}),
        json!({"result":{"session":{"id":"s"},"questions":[]}}),
        json!({"result":{"session":{"id":"s"},"approvals":[{}],"questions":[]}}),
    ] {
        let error = resolve_after_error(false, "reject", snapshot_reply)
            .await
            .unwrap_err();
        assert!(error.contains("approval not found or already resolved"));
        assert!(error.contains("核对待处理请求失败"));
    }
}
