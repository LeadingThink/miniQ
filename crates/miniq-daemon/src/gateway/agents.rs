use miniq_protocol::{ErrorCode, RpcError};
use miniq_tools::AgentBridge;
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

use super::common::{params, store_err, to_value};
use crate::state::AppState;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ListParams {
    session_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AgentParams {
    session_id: String,
    agent_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SendParams {
    session_id: String,
    agent_id: String,
    message: String,
}

pub(super) async fn list(state: &AppState, raw: Option<Value>) -> Result<Value, RpcError> {
    let input: ListParams = params(raw)?;
    state
        .store
        .get_session(&input.session_id)
        .map_err(store_err)?;
    let agents = state
        .agent_tasks
        .list(&input.session_id)
        .await
        .map_err(|error| RpcError::new(ErrorCode::InternalError, error.to_string()))?;
    to_value(json!({ "agents": agents }))
}

pub(super) fn history(state: &AppState, raw: Option<Value>) -> Result<Value, RpcError> {
    let input: miniq_protocol::AgentHistoryParams = params(raw)?;
    to_value(state.store.agent_history_page(&input).map_err(store_err)?)
}

pub(super) fn message(state: &AppState, raw: Option<Value>) -> Result<Value, RpcError> {
    let input: miniq_protocol::AgentMessageParams = params(raw)?;
    to_value(
        state
            .store
            .agent_history_message(&input)
            .map_err(store_err)?,
    )
}

pub(super) async fn send_message(state: &AppState, raw: Option<Value>) -> Result<Value, RpcError> {
    let input: SendParams = params(raw)?;
    if input.message.trim().is_empty() {
        return Err(RpcError::new(
            ErrorCode::InvalidParams,
            "message must not be empty",
        ));
    }
    let session = state
        .store
        .get_session(&input.session_id)
        .map_err(store_err)?;
    let workspace = state
        .store
        .get_workspace(&session.workspace_id)
        .map_err(store_err)?;
    let workspace_roots = std::iter::once(&workspace.path)
        .chain(workspace.additional_paths.iter())
        .map(PathBuf::from)
        .collect();
    let bridge = crate::agent_tasks::DaemonAgentBridge {
        state: state.clone(),
        session_id: input.session_id,
        workspace: PathBuf::from(&session.working_directory),
        workspace_roots,
        workspace_id: session.workspace_id,
        depth: 0,
        agent_id: None,
        cancel: CancellationToken::new(),
    };
    bridge
        .send(miniq_tools::AgentMessageRequest {
            recipient: input.agent_id,
            message: input.message,
            summary: None,
        })
        .await
        .map_err(|error| RpcError::new(ErrorCode::InvalidParams, error.to_string()))
}

pub(super) async fn action(
    state: &AppState,
    raw: Option<Value>,
    stop: bool,
) -> Result<Value, RpcError> {
    let input: AgentParams = params(raw)?;
    state
        .store
        .get_session(&input.session_id)
        .map_err(store_err)?;
    let result = if stop {
        state
            .agent_tasks
            .stop(&input.session_id, &input.agent_id)
            .await
    } else {
        state
            .agent_tasks
            .output(&input.session_id, &input.agent_id, false, Duration::ZERO)
            .await
    };
    result.map_err(|error| RpcError::new(ErrorCode::InvalidParams, error.to_string()))
}
