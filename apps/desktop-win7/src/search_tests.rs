use super::*;
use serde_json::json;

fn hit(session: &str, content: &str) -> Hit {
    Hit {
        id: format!("message-{session}"),
        session_id: session.into(),
        session_title: format!("会话 {session}"),
        role: "assistant".into(),
        content: content.into(),
        created_at: "2026-12-07T01:00:00Z".into(),
    }
}
fn cursor(id: &str) -> Cursor {
    Cursor {
        at: "2026-12-07T01:00:00Z".into(),
        id: id.into(),
    }
}

#[test]
fn search_rejects_stale_pages_and_errors_after_query_changes() {
    let mut search = Search::default();
    let old = search.begin("旧查询", false).unwrap();
    let current = search.begin("  新查询🦀  ", false).unwrap();
    assert!(!search.finish(
        &old,
        Ok(Page {
            matches: vec![hit("old", "旧正文")],
            next_cursor: None
        })
    ));
    assert!(!search.finish(&old, Err("旧错误".into())));
    assert_eq!(search.pending.as_ref(), Some(&current));
    assert!(search.finish(
        &current,
        Ok(Page {
            matches: vec![hit("new", "新正文")],
            next_cursor: None
        })
    ));
    assert_eq!(search.query, "新查询🦀");
    assert_eq!(search.hits[0].session_id, "new");
    search.clear();
    assert!(!search.finish(&current, Err("断开连接".into())));
    assert!(search.hits.is_empty() && search.error.is_none());
    assert!(search.begin(" \r\n ", false).is_none());
}

#[test]
fn search_pagination_preserves_results_and_cursor_on_retry() {
    let mut search = Search::default();
    let first = search.begin("文字", false).unwrap();
    assert!(search.begin("文字", true).is_none());
    search.finish(
        &first,
        Ok(Page {
            matches: vec![hit("a", "文字")],
            next_cursor: Some(cursor("a")),
        }),
    );
    let second = search.begin("文字", true).unwrap();
    assert_eq!(second.before, Some(cursor("a")));
    search.finish(&second, Err("临时失败".into()));
    assert_eq!(search.hits.len(), 1);
    assert_eq!(search.next, Some(cursor("a")));
    let retry = search.begin("文字", true).unwrap();
    search.finish(
        &retry,
        Ok(Page {
            matches: vec![hit("a", "重复会话"), hit("b", "完整匹配文字")],
            next_cursor: None,
        }),
    );
    assert_eq!(
        search
            .hits
            .iter()
            .map(|hit| hit.session_id.as_str())
            .collect::<Vec<_>>(),
        ["a", "b"]
    );
    assert!(search.error.is_none() && search.next.is_none());
    assert!(search.begin("文字", true).is_none());
}

#[test]
fn search_details_keep_long_unicode_and_nul_suffixes() {
    let content = format!("{}\0最后一行🦀\r\n", "完整匹配文字\n".repeat(10_000));
    let hit = hit("session-id", &content);
    let detail = hit.detail();
    assert!(detail.contains("会话 session-id"));
    assert!(detail.ends_with("\\0最后一行🦀\r\n"));
    assert!(detail.contains(
        &content
            .replace('\0', "\\0")
            .replace("\r\n", "\n")
            .replace('\n', "\r\n")
    ));
}

#[test]
fn search_rejects_nonadvancing_pagination_without_duplicating_results() {
    let mut search = Search::default();
    let first = search.begin("文本", false).unwrap();
    search.finish(
        &first,
        Ok(Page {
            matches: vec![hit("a", "文本")],
            next_cursor: Some(cursor("a")),
        }),
    );
    let more = search.begin("文本", true).unwrap();
    search.finish(
        &more,
        Ok(Page {
            matches: vec![hit("a", "文本")],
            next_cursor: Some(cursor("a")),
        }),
    );
    assert_eq!(search.hits.len(), 1);
    assert!(search.error.as_deref().unwrap().contains("未前进"));
}

#[tokio::test]
async fn search_rpc_keeps_query_and_pagination_and_reads_session_metadata() {
    use crate::connection::LocalDaemonEndpoint;
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = LocalDaemonEndpoint {
        port: listener.local_addr().unwrap().port(),
        token: "test".into(),
    };
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        while let Some(Ok(Message::Text(text))) = socket.next().await {
            let request: serde_json::Value = serde_json::from_str(&text).unwrap();
            assert_eq!(request["method"], "session.search");
            assert_eq!(
                request["params"],
                json!({"query":"中文 100%_","limit":50,"before":{"at":"2026-12-07T01:00:00Z","id":"cursor"}})
            );
            socket.send(Message::Text(json!({"jsonrpc":"2.0","id":request["id"],"result":{
                "matches":[{"id":"m","sessionId":"another-project","sessionTitle":"历史标题","role":"user","content":"完整正文🦀","createdAt":"2026-01-01"}],
                "nextCursor":null
            }}).to_string().into())).await.unwrap();
        }
    });
    let client = RpcClient::connect(&endpoint).await.unwrap();
    let request = Request {
        generation: 1,
        query: "中文 100%_".into(),
        before: Some(cursor("cursor")),
    };
    let page = request.execute(&client).await.unwrap();
    assert_eq!(page.matches[0].session_id, "another-project");
    assert_eq!(page.matches[0].content, "完整正文🦀");
    assert!(page.matches[0].label().contains("历史标题"));
    assert!(page.next_cursor.is_none());
    server.abort();
}
