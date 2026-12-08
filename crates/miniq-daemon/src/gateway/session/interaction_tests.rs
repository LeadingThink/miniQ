use super::*;
use crate::state::ApprovalDecision;
use miniq_models::mock::MockProvider;
use miniq_protocol::{RiskLevel, ToolCallStatus};
use std::sync::Arc;

#[tokio::test]
async fn open_only_offers_approvals_with_a_live_waiter() {
    for decision in [ApprovalDecision::Approve, ApprovalDecision::Reject] {
        let store = miniq_memory::Store::open_in_memory().unwrap();
        let workspace = store.create_workspace("/test", "test").unwrap();
        let session = store.create_session(&workspace.id, "test").unwrap();
        let state = AppState::new(store, "test".into(), Arc::new(MockProvider::text("unused")));
        let mut approvals = Vec::new();
        for id in ["live", "orphan", "closed", "other-live"] {
            let call = state
                .store
                .create_tool_call(
                    &session.id,
                    "shell",
                    &json!({"command":id}),
                    None,
                    ToolCallStatus::WaitingApproval,
                )
                .unwrap();
            approvals.push(
                state
                    .store
                    .create_approval(&session.id, &call.id, RiskLevel::High, "review")
                    .unwrap(),
            );
        }
        let live = state.register_approval(&approvals[0].id);
        drop(state.register_approval(&approvals[2].id));
        let _other_live = state.register_approval(&approvals[3].id);
        let params = || Some(json!({"sessionId":session.id}));
        let ids = |page: Value| {
            page["approvals"]
                .as_array()
                .unwrap()
                .iter()
                .map(|request| request["approval"]["id"].as_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ids(open(&state, params()).unwrap()),
            vec![approvals[0].id.clone(), approvals[3].id.clone()]
        );
        let resolve_params = || {
            Some(
                json!({"approvalId":approvals[0].id,"decision":if decision == ApprovalDecision::Approve { "approve" } else { "reject" }}),
            )
        };
        assert_eq!(
            crate::gateway::interaction::resolve_approval(&state, resolve_params()).unwrap(),
            json!({"resolved":true})
        );
        assert_eq!(live.await.unwrap(), decision);
        // Delivery consumes the waiter before the executor persists its decision.
        assert_eq!(
            ids(open(&state, params()).unwrap()),
            vec![approvals[3].id.clone()]
        );
        let repeated =
            crate::gateway::interaction::resolve_approval(&state, resolve_params()).unwrap_err();
        assert_eq!(repeated.message, "approval not found or already resolved");
        assert_eq!(
            state
                .store
                .list_pending_approval_requests(&session.id)
                .unwrap()
                .len(),
            4
        );
    }
}
