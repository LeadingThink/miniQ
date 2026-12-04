use std::collections::{BTreeMap, BTreeSet};

use miniq_protocol::{ErrorCode, ModelCallPurpose, ModelCallRecord, ModelCallStatus, RpcError};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::super::session_context::reported_input_usage;
use super::{params, store_err, to_value, AppState};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReplyUsageParams {
    session_id: String,
    reply_ids: Vec<String>,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct ReplyUsage {
    models: BTreeSet<String>,
    total_tokens: Option<u64>,
    cached_input_tokens: Option<u64>,
    uncached_input_tokens: Option<u64>,
    output_tokens: Option<u64>,
}

pub(in crate::gateway) fn get(state: &AppState, raw: Option<Value>) -> Result<Value, RpcError> {
    let mut input: ReplyUsageParams = params(raw)?;
    if input.reply_ids.len() > 100 {
        return Err(RpcError::new(
            ErrorCode::InvalidParams,
            "at most 100 reply IDs are allowed",
        ));
    }
    state
        .store
        .get_session(&input.session_id)
        .map_err(store_err)?;
    input.reply_ids.sort_unstable();
    input.reply_ids.dedup();
    let usage: BTreeMap<_, _> = state
        .store
        .reply_model_calls(&input.session_id, &input.reply_ids)
        .map_err(store_err)?
        .into_iter()
        .map(|(id, calls)| (id, summarize(&calls)))
        .collect();
    to_value(usage)
}

fn summarize(calls: &[ModelCallRecord]) -> ReplyUsage {
    let mut models = BTreeSet::new();
    let mut counts = Vec::new();
    for call in calls {
        if !matches!(
            call.trace.purpose,
            ModelCallPurpose::Task
                | ModelCallPurpose::Compaction
                | ModelCallPurpose::PlanReview
                | ModelCallPurpose::CompletionReview
        ) || call.status == ModelCallStatus::Running
        {
            continue;
        }
        if let Some(model) = call
            .response
            .model
            .as_ref()
            .or_else(|| call.request.as_ref().map(|r| &r.model))
        {
            models.insert(model.clone());
        }
        // A failed attempt can still report usage. Attempts with no provider
        // response must not erase the counts from successful requests.
        if call.status == ModelCallStatus::Completed || call.response.usage.is_some() {
            counts.push(call_counts(call));
        }
    }
    let sum = |index: usize| {
        if counts.is_empty() {
            return None;
        }
        counts
            .iter()
            .try_fold(0_u64, |sum, call| sum.checked_add(call[index]?))
    };
    ReplyUsage {
        models,
        total_tokens: sum(0),
        cached_input_tokens: sum(1),
        uncached_input_tokens: sum(2),
        output_tokens: sum(3),
    }
}

fn call_counts(call: &ModelCallRecord) -> [Option<u64>; 4] {
    let Some(usage) = &call.response.usage else {
        return [None; 4];
    };
    let input = reported_input_usage(call.request.as_ref().map(|r| r.api_protocol), Some(usage));
    let gemini = usage.get("usageMetadata").unwrap_or(usage);
    let output = usage["output_tokens"]
        .as_u64()
        .or_else(|| usage["completion_tokens"].as_u64())
        .or_else(|| {
            gemini["candidatesTokenCount"]
                .as_u64()?
                .checked_add(gemini["thoughtsTokenCount"].as_u64().unwrap_or(0))
        });
    let total = usage["total_tokens"]
        .as_u64()
        .or_else(|| gemini["totalTokenCount"].as_u64())
        .or_else(|| input.actual_input_tokens?.checked_add(output?));
    let uncached = input
        .actual_input_tokens
        .and_then(|total| total.checked_sub(input.cached_input_tokens?));
    [total, input.cached_input_tokens, uncached, output]
}

#[cfg(test)]
mod tests;
