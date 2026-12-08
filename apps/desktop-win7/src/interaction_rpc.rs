//! Reconcile uncertain delivery without replaying a user's approval decision.
use crate::{
    interaction::{resolve_params, Key, ResolutionOutcome},
    rpc::RpcClient,
};
use serde::Deserialize;
use serde_json::{json, Value};

#[derive(Deserialize)]
struct Identity {
    id: String,
}

#[derive(Deserialize)]
struct ApprovalRequest {
    approval: Identity,
}

// Required fields prevent incomplete/malformed snapshots from dismissing a
// request. HistoryPage intentionally defaults these lists for older history.
#[derive(Deserialize)]
struct PendingSnapshot {
    session: Identity,
    approvals: Vec<ApprovalRequest>,
    questions: Vec<Identity>,
}

pub async fn resolve(
    client: &RpcClient,
    session_id: &str,
    key: &Key,
    answer: &str,
) -> Result<ResolutionOutcome, String> {
    let (method, params) = resolve_params(key, answer)?;
    let result = client
        .call::<Value>(method, params)
        .await
        .and_then(|result| {
            if result["resolved"] == true {
                Ok(ResolutionOutcome::Applied)
            } else {
                Err("daemon 未确认处理成功".into())
            }
        });
    let error = match result {
        Ok(outcome) => return Ok(outcome),
        Err(error) => error,
    };
    let pending = async {
        let snapshot: PendingSnapshot = client
            .call(
                "session.open",
                json!({"sessionId":session_id,"limit":1,"includePayloads":false}),
            )
            .await?;
        if snapshot.session.id != session_id {
            return Err("返回了其他会话".to_string());
        }
        Ok(if key.question {
            snapshot
                .questions
                .iter()
                .any(|question| question.id == key.id)
        } else {
            snapshot
                .approvals
                .iter()
                .any(|request| request.approval.id == key.id)
        })
    }
    .await
    .map_err(|refresh_error| format!("{error}\n核对待处理请求失败：{refresh_error}"))?;
    if pending {
        Err(error)
    } else {
        // Absence does not prove which decision won, or even that one ran.
        Ok(ResolutionOutcome::Unavailable)
    }
}

#[cfg(test)]
#[path = "interaction_rpc_tests.rs"]
mod tests;
