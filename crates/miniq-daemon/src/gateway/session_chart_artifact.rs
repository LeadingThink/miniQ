use miniq_protocol::{ErrorCode, RpcError};
use serde::Deserialize;
use serde_json::{json, Value};

use super::common::{params, store_err};
use crate::state::AppState;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReadChartArtifactParams {
    session_id: String,
    artifact_id: String,
}

pub(super) fn read(state: &AppState, raw: Option<Value>) -> Result<Value, RpcError> {
    let input: ReadChartArtifactParams = params(raw)?;
    let content = state
        .store
        .read_chart_artifact(&input.session_id, &input.artifact_id)
        .map_err(store_err)?
        .ok_or_else(|| {
            RpcError::new(
                ErrorCode::InvalidParams,
                "chart artifact not found in session",
            )
        })?;
    Ok(json!({"content": content}))
}
