use super::*;
use crate::{
    interaction::Pending,
    rpc::{HistoryPage, SendOutcome},
};
use serde_json::json;

fn row(id: &str) -> SessionSummary {
    serde_json::from_value(json!({"id":id,"title":id})).unwrap()
}

#[test]
fn session_attention_preserves_live_events_over_a_list_in_flight() {
    let mut state = Sessions::default();
    let generation = state.refresh();
    let approval = json!({"type":"approval_requested","sessionId":"b","approval":{"id":"p"}});
    assert!(state.attention_event(&approval));
    assert!(!state.attention_event(&approval));
    let mut startup = row("a");
    startup.status = Some("waiting_approval".into());
    state.list(generation, vec![startup, row("b")]).unwrap();
    assert_eq!(state.attention_label("a"), Some("待处理"));
    assert_eq!(state.attention_label("b"), Some("待审批"));
    assert!(state.background_approval_notice(Some("a")));
    assert!(!state.background_approval_notice(Some("a")));

    let generation = state.refresh();
    let mut stale = row("b");
    stale.status = Some("waiting_approval".into());
    assert!(state.attention_event(&json!({"type":"turn_failed","sessionId":"b"})));
    state.list(generation, vec![stale]).unwrap();
    assert_eq!(state.attention_label("b"), None);
    assert!(state.attention_event(
        &json!({"type":"question_requested","sessionId":"b","question":{"id":"q"}})
    ));
    assert_eq!(state.attention_label("b"), Some("待回答"));
    assert!(!state.background_approval_notice(Some("a")));
    state.delete("b", &mut vec![row("b")]);
    assert!(!state.attention_event(&approval));
    assert_eq!(state.attention_label("b"), None);
}

#[test]
fn session_title_full_unicode_blank_and_exact_confirmation() {
    for blank in ["", " \r\n\t", "\u{3000}", "a\0b"] {
        assert!(title(blank).is_err());
    }
    let text = "  完整🦀e\u{301}标题  ".repeat(2000);
    let normalized = text.trim();
    assert_eq!(title(&text).unwrap(), normalized);
    let mut state = Sessions::default();
    let op = state
        .begin("a".into(), Change::Rename(text.clone()))
        .unwrap();
    assert_eq!(op.change, Change::Rename(normalized.into()));
    assert!(validate(&op, &json!({"id":"a","title":normalized})).is_ok());
    for response in [
        json!({}),
        json!({"id":"b","title":normalized}),
        json!({"id":"a","title":text}),
        json!({"id":"a","title":null}),
        json!({"id":"a","title":"short"}),
    ] {
        assert!(validate(&op, &response).is_err());
    }
}
#[test]
fn session_mutual_exclusion_retry_failure_retains_all_drafts() {
    let mut state = Sessions::default();
    state.drafts.insert("a".into(), "A完整草稿".into());
    state.drafts.insert("b".into(), "B完整草稿".into());
    assert!(state.begin("a".into(), Change::Rename(" ".into())).is_err());
    for change in [Change::Rename("new".into()), Change::Delete] {
        let op = state.begin("a".into(), change.clone()).unwrap();
        assert!(state.begin("b".into(), Change::Delete).is_err());
        assert!(state
            .begin("a".into(), Change::Rename("other".into()))
            .is_err());
        // A failed RPC only releases its exact operation; neither draft is consumed.
        assert!(state.finish(&op));
        let retry = state.begin("a".into(), change).unwrap();
        assert!(!state.finish(&op));
        assert!(state.finish(&retry));
        assert_eq!(state.drafts["a"], "A完整草稿");
        assert_eq!(state.drafts["b"], "B完整草稿");
    }
}
#[test]
fn session_deleted_stale_list_metadata_other_session_and_last_then_new() {
    let mut state = Sessions::default();
    let mut list = vec![row("a"), row("b")];
    state.drafts.insert("b".into(), "keep B".into());
    let stale = state.refresh();
    state.renamed("b", "B新🦀".into(), &mut list);
    state.delete("a", &mut list);
    assert_eq!(list.len(), 1);
    assert!(state.list(stale, vec![row("a"), row("b")]).is_none());
    let generation = state.refresh();
    let accepted = state.list(generation, vec![row("a"), row("b")]).unwrap();
    assert_eq!(accepted.len(), 1);
    assert_eq!(accepted[0].title.as_deref(), Some("B新🦀"));
    state.renamed("a", "resurrect".into(), &mut list);
    assert!(!state.alive("a"));
    assert_eq!(state.drafts["b"], "keep B");
    state.delete("b", &mut list);
    assert!(list.is_empty());
    assert!(state
        .begin("new".into(), Change::Rename("新会话".into()))
        .is_ok());
}
fn idle() -> SessionInteraction {
    let mut interaction = SessionInteraction::default();
    let page: HistoryPage =
        serde_json::from_value(json!({"messages":[],"session":{"status":"idle"}})).unwrap();
    interaction.restore(&page);
    interaction
}
#[test]
fn session_delete_only_blocks_local_work_and_daemon_busy_statuses() {
    let mut interaction = idle();
    assert!(can_delete(&interaction, false, false));
    interaction.reset(2);
    assert!(
        can_delete(&interaction, false, false),
        "an unavailable history snapshot must not make its session undeletable"
    );
    interaction = idle();
    assert!(!can_delete(&interaction, true, false));
    assert!(!can_delete(&interaction, false, true));
    for status in ["running", "cancelling"] {
        interaction.status = status.into();
        assert!(!can_delete(&interaction, false, false));
    }
    for status in ["", "idle", "failed", "waiting_approval", "unknown"] {
        interaction.status = status.into();
        assert!(can_delete(&interaction, false, false));
    }
    interaction = idle();
    interaction
        .pending
        .push(Pending::question(json!({"id":"q"})).unwrap());
    assert!(can_delete(&interaction, false, false));
    interaction.pending.clear();
    interaction
        .pending
        .push(Pending::approval(json!({"approval":{"id":"a"}})).unwrap());
    assert!(can_delete(&interaction, false, false));
    interaction.pending.clear();
    interaction.queue.push(json!({"id":"queued"}));
    assert!(can_delete(&interaction, false, false));
    interaction.queue.clear();
    interaction.begin_send();
    interaction.sent(&SendOutcome::Message(json!({"id":"m"})));
    assert!(
        !can_delete(&interaction, false, false),
        "receipt precedes running event"
    );
    interaction.event(&json!({"type":"turn_completed"}));
    assert!(can_delete(&interaction, false, false));
    interaction.begin_send();
    interaction.event(&json!({"type":"turn_completed"}));
    interaction.sent(&SendOutcome::Message(json!({"id":"m2"})));
    assert!(
        can_delete(&interaction, false, false),
        "late receipt cannot undo completion"
    );
}

#[test]
fn session_metadata_event_wins_over_older_rpc_confirmation() {
    let mut state = Sessions::default();
    let mut list = vec![row("a"), row("b")];
    let op = state
        .begin("a".into(), Change::Rename("mine".into()))
        .unwrap();
    state.renamed("a", "newer remote title".into(), &mut list);
    assert!(state.finish(&op));
    assert!(state.observed(&op));
    assert_eq!(list[0].title.as_deref(), Some("newer remote title"));
    assert_eq!(list[1].title.as_deref(), Some("b"));
}
