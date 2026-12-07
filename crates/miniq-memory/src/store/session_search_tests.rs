use super::*;
use miniq_protocol::Role;

fn session(store: &Store, path: &str, title: &str) -> String {
    let workspace = store.create_workspace(path, path).unwrap();
    store.create_session(&workspace.id, title).unwrap().id
}

#[test]
fn search_pages_cover_every_session_with_stable_ties_and_full_content() {
    let store = Store::open_in_memory().unwrap();
    let full = format!("关键词 {} 最后一行🦀", "完整正文".repeat(10_000));
    for (index, id) in ["msg-a", "msg-b", "msg-c", "msg-d"].iter().enumerate() {
        let session = session(
            &store,
            &format!("/project/{index}"),
            &format!("会话{index}"),
        );
        store
            .append_message_with_id(id, &session, Role::User, &full)
            .unwrap();
        if index == 0 {
            store
                .append_message_with_id("msg-0", &session, Role::Assistant, "关键词旧消息")
                .unwrap();
        }
    }
    store
        .conn
        .lock()
        .unwrap()
        .execute(
            "UPDATE messages SET created_at = '2026-12-07T00:00:00Z'",
            [],
        )
        .unwrap();
    let first = store.search_sessions_page(" 关键词 ", 2, None).unwrap();
    assert_eq!(
        first
            .matches
            .iter()
            .map(|hit| hit.message.id.as_str())
            .collect::<Vec<_>>(),
        ["msg-d", "msg-c"]
    );
    assert_eq!(first.matches[0].session_title, "会话3");
    assert_eq!(first.matches[0].message.content, full);
    let next = store
        .search_sessions_page("关键词", 2, first.next_cursor.as_ref())
        .unwrap();
    assert_eq!(
        next.matches
            .iter()
            .map(|hit| hit.message.id.as_str())
            .collect::<Vec<_>>(),
        ["msg-b", "msg-a"]
    );
    assert!(next.next_cursor.is_none());
    assert_eq!(store.search_messages("关键词", 10).unwrap().len(), 4);
}

#[test]
fn search_treats_sql_wildcards_literally_and_ignores_internal_and_inherited_messages() {
    let store = Store::open_in_memory().unwrap();
    let a = session(&store, "/a", "A");
    let b = session(&store, "/b", "B");
    store
        .append_message(&a, Role::User, r"模板 100%_C:\输入🦀 Needle")
        .unwrap();
    store
        .append_message(&b, Role::Assistant, "100anythingX Needle")
        .unwrap();
    store
        .append_message(&b, Role::System, r"100%_C:\输入🦀")
        .unwrap();
    let inherited = store
        .append_message(&b, Role::User, r"100%_C:\输入🦀")
        .unwrap();
    store
        .conn
        .lock()
        .unwrap()
        .execute(
            "UPDATE messages SET inherited = 1 WHERE id = ?1",
            [&inherited.id],
        )
        .unwrap();
    assert_eq!(
        store.search_messages(r"100%_C:\输入🦀", 20).unwrap().len(),
        1
    );
    assert_eq!(store.search_messages("needle", 20).unwrap().len(), 2);
    assert!(store
        .search_messages("does-not-exist", 20)
        .unwrap()
        .is_empty());
    assert!(store.search_messages("  ", 20).unwrap().is_empty());
    assert!(store.search_messages("needle", 0).unwrap().is_empty());
}

#[test]
fn search_reads_durable_history_and_uses_the_current_session_title() {
    let data = tempfile::tempdir().unwrap();
    let path = data.path().join("history.sqlite");
    let store = Store::open(&path).unwrap();
    let id = session(&store, "/persisted", "旧标题");
    store
        .append_message(&id, Role::Assistant, "很久以前的匹配正文")
        .unwrap();
    drop(store);
    let reopened = Store::open(&path).unwrap();
    reopened.update_session_title(&id, "新标题").unwrap();
    let page = reopened.search_sessions_page("匹配", 50, None).unwrap();
    assert_eq!(page.matches[0].session_title, "新标题");
    assert_eq!(page.matches[0].message.session_id, id);
    assert!(page.next_cursor.is_none());
}
