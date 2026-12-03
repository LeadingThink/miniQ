use super::*;
use crate::{
    attachments::{Attachment, Drafts},
    connection::LocalDaemonEndpoint,
};
use futures_util::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::Message;

#[tokio::test]
async fn attachment_only_local_websocket_message_queued_and_failure() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = LocalDaemonEndpoint {
        port: listener.local_addr().unwrap().port(),
        token: "attachment-test".into(),
    };
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        let mut sends = 0;
        while let Some(Ok(Message::Text(text))) = socket.next().await {
            let request: Value = serde_json::from_str(&text).unwrap();
            let mut response = json!({"jsonrpc":"2.0","id":request["id"]});
            if request["method"] == "session.list" {
                response["result"] = json!({"sessions":[]});
            } else {
                assert_eq!(request["method"], "session.sendMessage");
                let expected = vec!["C:/中文/图片.png"; if sends == 0 { 1 } else { 2 }];
                assert_eq!(
                    request["params"],
                    json!({"sessionId":"original", "message":{"role":"user","content":"","attachments":expected}})
                );
                let entity = json!({"id":format!("m{sends}"),"role":"user","content":"", "attachments":[{"path":"C:/中文/图片.png","name":"图片.png","mimeType":"image/png"}]});
                match sends {
                    0 => response["result"] = json!({"message":entity}),
                    1 => response["result"] = json!({"queued":entity}),
                    _ => response["error"] = json!({"code":-32603,"message":"rejected"}),
                }
                sends += 1;
            }
            socket
                .send(Message::Text(response.to_string().into()))
                .await
                .unwrap();
        }
    });
    let client = RpcClient::connect(&endpoint).await.unwrap();
    let bridge = start(client, &Handle::current());
    let mut drafts = Drafts::default();
    let attachment = Attachment {
        path: "C:/中文/图片.png".into(),
        name: "图片.png".into(),
        mime_type: Some("image/png".into()),
    };
    for id in 0..3 {
        drafts.add("original".into(), vec![attachment.clone()]);
        let (ids, paths) = drafts.snapshot("original");
        let request = Request {
            generation: 7,
            id,
            kind: RequestKind::Send,
        };
        bridge
            .commands
            .send(Command::Send {
                request,
                session_id: "original".into(),
                text: String::new(),
                attachments: paths,
                attachment_ids: ids.clone(),
            })
            .unwrap();
        drafts.add("original".into(), vec![attachment.clone()]);
        drafts.add("other".into(), vec![attachment.clone()]);
        let notice = tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                match bridge.notices.try_recv() {
                    Ok(Notice::Sessions(..)) => {}
                    Ok(notice) => break notice,
                    Err(_) => tokio::task::yield_now().await,
                }
            }
        })
        .await
        .unwrap();
        match notice {
            Notice::Sent {
                request: actual,
                session_id,
                text,
                attachment_ids,
                outcome,
            } => {
                assert_eq!(actual, request);
                assert_eq!(text, "");
                assert_eq!(attachment_ids, ids);
                let value = match outcome {
                    SendOutcome::Message(v) if id == 0 => v,
                    SendOutcome::Queued(v) if id == 1 => v,
                    _ => panic!("wrong outcome"),
                };
                assert_eq!(
                    crate::attachments::from_message(&value),
                    vec![attachment.clone()]
                );
                drafts.remove(&session_id, &attachment_ids);
                assert_eq!(drafts.items("original").len(), 1);
            }
            Notice::Error {
                request: actual,
                error,
            } if id == 2 => {
                assert_eq!(actual, Some(request));
                assert_eq!(error, "rejected");
                assert_eq!(drafts.items("original").len(), ids.len() + 1);
            }
            _ => panic!("unexpected notice"),
        }
        assert_eq!(drafts.items("other").len(), id as usize + 1);
    }
    drop(bridge);
    server.abort();
}
