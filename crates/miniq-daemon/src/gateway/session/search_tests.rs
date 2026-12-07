use super::*;
use miniq_memory::Store;
use miniq_models::mock::MockProvider;
use std::sync::Arc;

#[test]
fn session_search_contract_preserves_matches_and_adds_cursor_and_titles() {
    let store = Store::open_in_memory().unwrap();
    let workspace = store
        .create_workspace("/search-contract", "search")
        .unwrap();
    for index in 0..3 {
        let session = store
            .create_session(&workspace.id, &format!("会话{index}"))
            .unwrap();
        store
            .append_message(&session.id, Role::User, "查找完整正文")
            .unwrap();
    }
    let state = AppState::new(
        store,
        "test-only".into(),
        Arc::new(MockProvider::text("unused")),
    );
    let first = search(&state, Some(json!({"query":"查找","limit":2}))).unwrap();
    assert_eq!(first["matches"].as_array().unwrap().len(), 2);
    assert!(first["matches"][0]["sessionTitle"]
        .as_str()
        .unwrap()
        .starts_with("会话"));
    assert_eq!(first["matches"][0]["content"], "查找完整正文");
    let next = search(
        &state,
        Some(json!({"query":"查找","limit":2,"before":first["nextCursor"]})),
    )
    .unwrap();
    assert_eq!(next["matches"].as_array().unwrap().len(), 1);
    assert_eq!(next["nextCursor"], Value::Null);
    assert_ne!(
        first["matches"][0]["sessionId"],
        next["matches"][0]["sessionId"]
    );
    assert_eq!(
        search(&state, Some(json!({"query":"  "}))).unwrap(),
        json!({"matches":[],"nextCursor":null})
    );
    assert!(search(&state, Some(json!({"query":"查找","before":{"at":"x"}}))).is_err());
}
