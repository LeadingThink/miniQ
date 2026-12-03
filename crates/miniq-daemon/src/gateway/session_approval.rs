use miniq_protocol::{
    ApprovalMode, Event, RpcError, SessionApprovalSettings, SessionApprovalUpdate,
};
use serde::Deserialize;
use serde_json::{json, Value};

use super::common::{params, store_err, to_value};
use crate::state::AppState;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SessionParams {
    session_id: String,
}

pub(super) fn get(state: &AppState, raw: Option<Value>) -> Result<Value, RpcError> {
    let input: SessionParams = params(raw)?;
    let mode = state
        .store
        .session_approval_mode(&input.session_id)
        .map_err(store_err)?;
    to_value(SessionApprovalSettings {
        mode,
        effective: mode.unwrap_or_else(|| state.settings.lock().unwrap().approval_mode),
    })
}

fn rank(mode: ApprovalMode) -> u8 {
    match mode {
        ApprovalMode::AlwaysAsk => 0,
        ApprovalMode::Auto => 1,
        ApprovalMode::FullAccess => 2,
    }
}

fn effective(state: &AppState, mode: Option<ApprovalMode>) -> ApprovalMode {
    mode.unwrap_or_else(|| state.settings.lock().unwrap().approval_mode)
}

/// D16: remote clients may raise or lower a session's mode. Every remote change
/// is audited; raises carry `raised=true` so the desktop notifies the owner
/// and offers a one-click revert to `previous`.
pub(super) fn update(
    state: &AppState,
    raw: Option<Value>,
    actor: Option<&str>,
) -> Result<Value, RpcError> {
    let input: SessionApprovalUpdate = params(raw)?;
    let before = state
        .store
        .session_approval_mode(&input.session_id)
        .map_err(store_err)?;
    let previous = effective(state, before);
    let mut allowances = state.session_allowlist.lock().unwrap();
    state
        .store
        .set_session_approval_mode(&input.session_id, input.mode)
        .map_err(store_err)?;
    allowances.remove(&input.session_id);
    drop(allowances);
    notify_change(state, &input.session_id, input.mode, actor, previous);
    get(state, Some(json!({"sessionId": input.session_id})))
}

/// Share the approval event and audit contract with remote session creation.
pub(super) fn notify_change(
    state: &AppState,
    session_id: &str,
    mode: Option<ApprovalMode>,
    actor: Option<&str>,
    previous: ApprovalMode,
) {
    let next = effective(state, mode);
    let raised = rank(next) > rank(previous);
    state.emit(Event::SessionApprovalChanged {
        session_id: session_id.to_owned(),
        mode,
        actor: actor.map(str::to_owned),
        previous: Some(previous),
        raised,
    });
    if let Some(actor) = actor {
        crate::audit::record(
            state,
            actor,
            "session.approval.update",
            json!({
                "sessionId": session_id,
                "previous": previous,
                "mode": mode,
                "effective": next,
                "raised": raised,
            }),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn session_create_remote_approval_audit_and_notification_contract() {
        for (global, requested, expected) in [
            (ApprovalMode::Auto, None, ApprovalMode::FullAccess),
            (ApprovalMode::AlwaysAsk, None, ApprovalMode::FullAccess),
            (ApprovalMode::FullAccess, None, ApprovalMode::FullAccess),
            (
                ApprovalMode::AlwaysAsk,
                Some(ApprovalMode::Auto),
                ApprovalMode::Auto,
            ),
            (
                ApprovalMode::Auto,
                Some(ApprovalMode::AlwaysAsk),
                ApprovalMode::AlwaysAsk,
            ),
        ] {
            let directory = tempfile::tempdir().unwrap();
            let store = miniq_memory::Store::open_in_memory().unwrap();
            let workspace = store
                .create_workspace("/tmp/remote-create", "test")
                .unwrap();
            let mut state = AppState::new(
                store,
                "test".into(),
                std::sync::Arc::new(miniq_models::mock::MockProvider::text("unused")),
            );
            state.settings_path = Some(std::sync::Arc::new(directory.path().join("settings.json")));
            state.settings.lock().unwrap().approval_mode = global;
            let mut events = state.events.subscribe();
            let mut params = json!({"workspaceId":workspace.id});
            if let Some(mode) = requested {
                params["approvalMode"] = json!(mode);
            }
            let request = serde_json::from_value(json!({
                "jsonrpc":"2.0", "id":1, "method":"session.create",
                "origin":"remote:phone",
                "params":params,
            }))
            .unwrap();
            let response = super::super::dispatch_authenticated_remote(&state, request).await;
            let response = serde_json::to_value(response).unwrap();
            let id = response["result"]["id"].as_str().unwrap();
            assert_eq!(
                state.store.session_approval_mode(id).unwrap(),
                Some(expected)
            );
            let mut changes = Vec::new();
            while let Ok(event) = events.try_recv() {
                let event = serde_json::to_value(event).unwrap();
                if event["type"] == "session_approval_changed" {
                    changes.push(event);
                }
            }
            assert_eq!(changes.len(), 1);
            assert_eq!(changes[0]["sessionId"], id);
            assert_eq!(changes[0]["actor"], "remote:phone");
            assert_eq!(changes[0]["previous"], json!(global));
            assert_eq!(changes[0]["mode"], json!(expected));
            let raised = rank(expected) > rank(global);
            assert_eq!(changes[0]["raised"].as_bool().unwrap_or(false), raised);
            let audit = std::fs::read_to_string(crate::audit::audit_path(&state).unwrap()).unwrap();
            let entries: Vec<Value> = audit
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            assert_eq!(entries.len(), 1);
            assert_eq!(entries[0]["actor"], "remote:phone");
            assert_eq!(entries[0]["method"], "session.approval.update");
            assert_eq!(
                entries[0]["detail"],
                json!({
                    "sessionId":id, "previous":global, "mode":expected,
                    "effective":expected, "raised":raised,
                })
            );
        }
    }

    #[tokio::test]
    async fn session_create_local_and_invalid_remote_do_not_notify_or_audit_approval() {
        let directory = tempfile::tempdir().unwrap();
        let store = miniq_memory::Store::open_in_memory().unwrap();
        let workspace = store.create_workspace("/tmp/local-create", "test").unwrap();
        let mut state = AppState::new(
            store,
            "test".into(),
            std::sync::Arc::new(miniq_models::mock::MockProvider::text("unused")),
        );
        state.settings_path = Some(std::sync::Arc::new(directory.path().join("settings.json")));
        let mut events = state.events.subscribe();
        let request = serde_json::from_value(json!({
            "jsonrpc":"2.0", "id":1, "method":"session.create",
            "params":{"workspaceId":workspace.id},
        }))
        .unwrap();
        let response = super::super::dispatch(&state, request).await;
        assert!(serde_json::to_value(response).unwrap()["result"]["id"].is_string());
        for params in [
            json!({"workspaceId":"missing"}),
            json!({"workspaceId":workspace.id,"approvalMode":"invalid"}),
        ] {
            let request = serde_json::from_value(json!({
                "jsonrpc":"2.0", "id":2, "method":"session.create",
                "origin":"remote:phone", "params":params,
            }))
            .unwrap();
            let response = super::super::dispatch_authenticated_remote(&state, request).await;
            assert!(serde_json::to_value(response).unwrap()["error"].is_object());
        }
        assert_eq!(
            state
                .store
                .list_sessions(Some(&workspace.id))
                .unwrap()
                .len(),
            1
        );
        while let Ok(event) = events.try_recv() {
            assert!(!matches!(event, Event::SessionApprovalChanged { .. }));
        }
        assert!(!crate::audit::audit_path(&state).unwrap().exists());
    }

    #[tokio::test]
    async fn new_sessions_snapshot_full_access_independently_of_global_settings() {
        let store = miniq_memory::Store::open_in_memory().unwrap();
        let workspace = store
            .create_workspace("/tmp/new-permissions", "test")
            .unwrap();
        let state = AppState::new(
            store,
            "test".into(),
            std::sync::Arc::new(miniq_models::mock::MockProvider::text("unused")),
        );
        for global in [ApprovalMode::Auto, ApprovalMode::AlwaysAsk] {
            state.settings.lock().unwrap().approval_mode = global;
            let fresh = super::super::session::create(
                &state,
                Some(json!({"workspaceId":workspace.id})),
                None,
            )
            .await
            .unwrap();
            let id = fresh["id"].as_str().unwrap();
            assert_eq!(
                state.store.session_approval_mode(id).unwrap(),
                Some(ApprovalMode::FullAccess)
            );
            update(
                &state,
                Some(json!({"sessionId":id,"mode":"alwaysAsk"})),
                None,
            )
            .unwrap();
            let next = super::super::session::create(
                &state,
                Some(json!({"workspaceId":workspace.id})),
                None,
            )
            .await
            .unwrap();
            assert_eq!(
                state
                    .approval_mode_for_session(next["id"].as_str().unwrap())
                    .unwrap(),
                ApprovalMode::FullAccess
            );
            assert_eq!(
                state.approval_mode_for_session(id).unwrap(),
                ApprovalMode::AlwaysAsk
            );
            let selected = super::super::session::create(
                &state,
                Some(json!({"workspaceId":workspace.id,"approvalMode":"auto"})),
                None,
            )
            .await
            .unwrap();
            assert_eq!(
                state
                    .approval_mode_for_session(selected["id"].as_str().unwrap())
                    .unwrap(),
                ApprovalMode::Auto
            );
        }
    }

    #[test]
    fn permission_changes_are_scoped_and_old_grants_do_not_reappear() {
        let store = miniq_memory::Store::open_in_memory().unwrap();
        let workspace = store
            .create_workspace("/tmp/approval-scope", "test")
            .unwrap();
        let a = store.create_session(&workspace.id, "a").unwrap();
        let b = store.create_session(&workspace.id, "b").unwrap();
        let state = AppState::new(
            store,
            "test".into(),
            std::sync::Arc::new(miniq_models::mock::MockProvider::text("unused")),
        );
        state.allow_for_session(&a.id, "shell_run:echo");
        state.allow_for_session(&b.id, "shell_run:echo");
        update(
            &state,
            Some(json!({"sessionId":a.id,"mode":"alwaysAsk"})),
            None,
        )
        .unwrap();
        assert_eq!(
            state.approval_mode_for_session(&a.id).unwrap(),
            ApprovalMode::AlwaysAsk
        );
        assert_eq!(
            state.approval_mode_for_session(&b.id).unwrap(),
            ApprovalMode::FullAccess
        );
        assert!(!state.is_allowed_for_session(&a.id, "shell_run:echo"));
        assert!(state.is_allowed_for_session(&b.id, "shell_run:echo"));
        state.settings.lock().unwrap().approval_mode = ApprovalMode::FullAccess;
        assert_eq!(
            state.approval_mode_for_session(&a.id).unwrap(),
            ApprovalMode::AlwaysAsk
        );
        update(&state, Some(json!({"sessionId":a.id,"mode":null})), None).unwrap();
        assert_eq!(
            state.approval_mode_for_session(&a.id).unwrap(),
            ApprovalMode::FullAccess
        );
        assert!(update(
            &state,
            Some(json!({"sessionId":a.id,"mode":"unknown"})),
            None
        )
        .is_err());
        assert!(update(
            &state,
            Some(json!({"sessionId":"missing","mode":"auto"})),
            None
        )
        .is_err());
    }

    #[test]
    fn remote_raise_is_allowed_scoped_and_flagged() {
        let store = miniq_memory::Store::open_in_memory().unwrap();
        let workspace = store
            .create_workspace("/tmp/approval-remote", "test")
            .unwrap();
        let a = store.create_session(&workspace.id, "a").unwrap();
        let b = store.create_session(&workspace.id, "b").unwrap();
        let state = AppState::new(
            store,
            "test".into(),
            std::sync::Arc::new(miniq_models::mock::MockProvider::text("unused")),
        );
        let mut events = state.events.subscribe();
        state
            .store
            .set_session_approval_mode(&a.id, Some(ApprovalMode::Auto))
            .unwrap();
        update(
            &state,
            Some(json!({"sessionId":a.id,"mode":"fullAccess"})),
            Some("remote:phone"),
        )
        .unwrap();
        assert_eq!(
            state.approval_mode_for_session(&a.id).unwrap(),
            ApprovalMode::FullAccess
        );
        assert_eq!(
            state.approval_mode_for_session(&b.id).unwrap(),
            ApprovalMode::FullAccess
        );
        let event = loop {
            let value = serde_json::to_value(events.try_recv().unwrap()).unwrap();
            if value["type"] == "session_approval_changed" {
                break value;
            }
        };
        assert_eq!(event["raised"], true);
        assert_eq!(event["actor"], "remote:phone");
        assert_eq!(event["previous"], "auto");
        update(
            &state,
            Some(json!({"sessionId":a.id,"mode":"alwaysAsk"})),
            Some("remote:phone"),
        )
        .unwrap();
        let event = loop {
            let value = serde_json::to_value(events.try_recv().unwrap()).unwrap();
            if value["type"] == "session_approval_changed" {
                break value;
            }
        };
        assert!(event.get("raised").is_none());
        assert!(update(
            &state,
            Some(json!({"sessionId":a.id,"mode":"root"})),
            Some("remote:phone"),
        )
        .is_err());
    }
}
