//! Terminal-parity session maintenance: undo the last exchange, force a
//! context compaction, and report how much of the model context is in use.

use miniq_protocol::{ApiProtocol, ErrorCode, Event, RecentRequestUsage, Role, RpcError};
use serde::Deserialize;
use serde_json::{json, Value};

use super::common::{params, store_err, to_value};
use super::session_queue::emit_queue_changed;
use crate::state::AppState;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UndoParams {
    session_id: String,
    #[serde(default)]
    message_id: Option<String>,
    /// Restore files edited after the undone prompt (default true).
    #[serde(default = "default_true")]
    restore_files: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionParams {
    session_id: String,
}

/// Remove the latest (or given) user prompt and everything after it, and
/// restore files the agent changed since then from their checkpoints.
pub(super) fn undo(state: &AppState, raw: Option<Value>) -> Result<Value, RpcError> {
    let input: UndoParams = params(raw)?;
    state
        .store
        .get_session(&input.session_id)
        .map_err(store_err)?;
    let message_id = match input.message_id {
        Some(id) => id,
        None => state
            .store
            .list_messages(&input.session_id)
            .map_err(store_err)?
            .into_iter()
            .rev()
            .find(|message| message.role == Role::User)
            .map(|message| message.id)
            .ok_or_else(|| RpcError::new(ErrorCode::InvalidParams, "nothing to undo"))?,
    };
    if state.begin_turn(&input.session_id).is_none() {
        return Err(RpcError::new(
            ErrorCode::SessionBusy,
            "session already has an active turn",
        ));
    }
    let result = undo_locked(state, &input.session_id, &message_id, input.restore_files);
    state.end_turn(&input.session_id);
    result
}

fn undo_locked(
    state: &AppState,
    session_id: &str,
    message_id: &str,
    restore_files: bool,
) -> Result<Value, RpcError> {
    // Checkpoint rows are deleted with the transcript, so read them first.
    let checkpoints = state
        .store
        .checkpoints_since_user_message(session_id, message_id)
        .map_err(store_err)?;
    let recovery =
        super::session_redo::before_undo(state, if restore_files { &checkpoints } else { &[] })?;
    let rewrite = state
        .store
        .undo_session_with_file_recovery(session_id, message_id)
        .map_err(store_err)?;
    let mut restored = Vec::new();
    let mut failed = Vec::new();
    if restore_files {
        // Newest first so the oldest backup (pre-turn content) wins.
        let mut seen = std::collections::HashSet::new();
        for checkpoint in checkpoints.iter().rev() {
            match super::interaction::restore_checkpoint(checkpoint) {
                Ok(()) => {
                    let _ = state.store.append_audit_event(
                        Some(session_id),
                        "checkpoint_rollback",
                        &json!({"checkpointId": checkpoint.id, "path": checkpoint.abs_path, "reason": "undo"}),
                    );
                    if seen.insert(checkpoint.abs_path.clone()) {
                        restored.push(checkpoint.abs_path.clone());
                    }
                }
                Err(error) => {
                    failed.push(json!({"path": checkpoint.abs_path, "error": error.message}))
                }
            }
        }
        // Report in first-edited order.
        restored.reverse();
    }
    let redo_error = super::session_redo::after_undo(state, session_id, recovery)
        .err()
        .map(|error| error.message);
    let _ = state.store.append_audit_event(
        Some(session_id),
        "session_undo",
        &json!({"messageId": message_id, "restoredFiles": restored.len()}),
    );
    state.emit(Event::SessionRewritten {
        session_id: session_id.to_string(),
        message: rewrite.message.clone(),
        removed_message_ids: rewrite.removed_message_ids.clone(),
        removed_tool_call_ids: rewrite.removed_tool_call_ids,
        removed_artifact_ids: rewrite.removed_artifact_ids,
    });
    emit_queue_changed(state, session_id);
    to_value(json!({
        "removedMessage": rewrite.message,
        "removedMessageIds": rewrite.removed_message_ids,
        "restoredFiles": restored,
        "failedFiles": failed,
        "redoAvailable": redo_error.is_none(),
        "redoError": redo_error,
    }))
}

/// Summarize the conversation now instead of waiting for the automatic
/// threshold. The newest user exchange is preserved verbatim.
pub(super) async fn compact(state: &AppState, raw: Option<Value>) -> Result<Value, RpcError> {
    let input: SessionParams = params(raw)?;
    let session = state
        .store
        .get_session(&input.session_id)
        .map_err(store_err)?;
    let Some(cancel) = state.begin_turn(&input.session_id) else {
        return Err(RpcError::new(
            ErrorCode::SessionBusy,
            "session already has an active turn",
        ));
    };
    let result = compact_locked(state, &session, cancel).await;
    state.end_turn(&input.session_id);
    result
}

async fn compact_locked(
    state: &AppState,
    session: &miniq_protocol::Session,
    cancel: tokio_util::sync::CancellationToken,
) -> Result<Value, RpcError> {
    let session_id = session.id.as_str();
    let internal = |error: String| RpcError::new(ErrorCode::InternalError, error);
    let messages = state.store.list_messages(session_id).map_err(store_err)?;
    let Some(last) = messages.last() else {
        return to_value(json!({"compacted": false, "reason": "empty"}));
    };
    let snapshot = state
        .store
        .get_model_context(session_id)
        .map_err(store_err)?;
    let config = state
        .provider_config_for_session(session_id, None)
        .map_err(|error| internal(error.to_string()))?;
    let model_identity = crate::session_models::model_identity(config.as_ref());
    let previous_identity = snapshot
        .as_ref()
        .and_then(|snapshot| snapshot.model_identity.clone());
    let workspace_path = std::path::PathBuf::from(&session.working_directory);
    let roots = crate::turn_context::roots_for(state, &session.workspace_id).map_err(internal)?;
    let approval_mode = state
        .approval_mode_for_session(session_id)
        .map_err(|error| internal(error.to_string()))?;
    let previous_sections = crate::turn_context::previous(state, session_id);
    let context_state = crate::turn_context::build(
        state,
        crate::turn_context::TurnContextInput {
            workspace_path: &workspace_path,
            model: config.as_ref().map(|config| config.model.as_str()),
            roots: &roots,
            skills_block: "",
            goal: None,
            plan: "",
            memory_target: None,
            external_paths_allowed: crate::executor::approval::external_paths_allowed(
                approval_mode,
            ),
            side: crate::side_conversation::is_side(&state.store, session_id),
        },
    );
    let mut history = crate::turn_context::history(
        &context_state,
        previous_sections.as_deref(),
        &messages,
        snapshot,
    );
    crate::session_models::isolate_native_context(
        &mut history,
        previous_identity.as_deref(),
        model_identity.as_deref(),
    );
    let mut policy = crate::turn::context_policy();
    policy.soft_limit_tokens = 1;
    policy.auto_limit = false;
    policy.preserve_recent_messages = 2;
    let turn_id = miniq_memory::new_id("compact");
    let provider = crate::observed_provider::ObservedProvider::new(
        state.provider_from_config(config),
        state.store.clone(),
        session_id.to_owned(),
        None,
        turn_id,
        Some(last.id.clone()),
    );
    let (events, mut drain) = tokio::sync::mpsc::channel(64);
    let drainer = tokio::spawn(async move { while drain.recv().await.is_some() {} });
    let outcome =
        miniq_agent::compact_history(&provider, history, &[], &policy, 2, &events, &cancel).await;
    drop(events);
    let _ = drainer.await;
    let outcome = outcome.map_err(|error| internal(error.to_string()))?;
    if !outcome.compacted {
        return to_value(json!({
            "compacted": false,
            "reason": "nothing_to_compact",
            "estimatedTokensBefore": outcome.estimated_tokens_before,
            "estimatedTokensAfter": outcome.estimated_tokens_after,
        }));
    }
    let mut persisted = outcome.messages.into_iter().skip(1).collect::<Vec<_>>();
    crate::security::redact_provider_history(&mut persisted);
    let persisted = serde_json::to_value(persisted).map_err(|error| internal(error.to_string()))?;
    state
        .store
        .save_model_context(session_id, &last.id, &persisted, model_identity.as_deref())
        .map_err(store_err)?;
    let _ = state.store.append_audit_event(
        Some(session_id),
        "context_compacted",
        &json!({
            "manual": true,
            "estimatedTokensBefore": outcome.estimated_tokens_before,
            "estimatedTokensAfter": outcome.estimated_tokens_after,
        }),
    );
    state.emit(Event::ContextCompacted {
        session_id: session_id.to_string(),
        estimated_tokens_before: outcome.estimated_tokens_before,
        estimated_tokens_after: outcome.estimated_tokens_after,
    });
    to_value(json!({
        "compacted": true,
        "estimatedTokensBefore": outcome.estimated_tokens_before,
        "estimatedTokensAfter": outcome.estimated_tokens_after,
    }))
}

/// Estimated context occupancy for status lines. Cheap: no model request
/// except a cached (and time-bounded) capability lookup.
pub(super) async fn context_usage(state: &AppState, raw: Option<Value>) -> Result<Value, RpcError> {
    let input: SessionParams = params(raw)?;
    let session = state
        .store
        .get_session(&input.session_id)
        .map_err(store_err)?;
    let messages = state
        .store
        .list_messages(&input.session_id)
        .map_err(store_err)?;
    let snapshot = state
        .store
        .get_model_context(&input.session_id)
        .map_err(store_err)?;
    let workspace_path = std::path::PathBuf::from(&session.working_directory);
    let roots = crate::turn_context::roots_for(state, &session.workspace_id)
        .map_err(|error| RpcError::new(ErrorCode::InternalError, error))?;
    let approval_mode = state
        .approval_mode_for_session(&input.session_id)
        .map_err(store_err)?;
    let skills_block = crate::turn_context::skill_candidates(state, &workspace_path, &messages);
    let previous_sections = crate::turn_context::previous(state, &input.session_id);
    let config = state
        .provider_config_for_session(&input.session_id, None)
        .ok()
        .flatten();
    let context_state = crate::turn_context::build(
        state,
        crate::turn_context::TurnContextInput {
            workspace_path: &workspace_path,
            model: config.as_ref().map(|config| config.model.as_str()),
            roots: &roots,
            skills_block: &skills_block,
            goal: None,
            plan: "",
            memory_target: None,
            external_paths_allowed: crate::executor::approval::external_paths_allowed(
                approval_mode,
            ),
            side: crate::side_conversation::is_side(&state.store, &input.session_id),
        },
    );
    let history = crate::turn_context::history(
        &context_state,
        previous_sections.as_deref(),
        &messages,
        snapshot,
    );
    // Count the tools a real request would send, not an empty tool list: the
    // tool schemas are a large part of every request.
    let tools = crate::executor::session_tool_specs(state, config.as_ref());
    let estimated = miniq_agent::estimate_request_tokens(&history, &tools);
    let categories = category_usage(&history, &tools, estimated);
    let last_call = state
        .store
        .model_calls_page(&miniq_protocol::ModelCallsParams {
            session_id: input.session_id.clone(),
            agent_id: None,
            before: None,
            limit: 20,
        })
        .ok()
        .and_then(|page| {
            page.calls.into_iter().find(|call| {
                call.agent_id.is_none()
                    && call.trace.purpose == miniq_protocol::ModelCallPurpose::Task
            })
        });
    let recent_request = last_call.as_ref().map(|call| {
        let protocol = call.request.as_ref().map(|request| request.api_protocol);
        reported_input_usage(protocol, call.response.usage.as_ref())
    });
    let mut capabilities = match config {
        Some(config) => {
            let provider = state.provider_from_config(Some(config));
            tokio::time::timeout(std::time::Duration::from_secs(3), provider.capabilities())
                .await
                .ok()
                .unwrap_or_default()
        }
        None => Default::default(),
    };
    capabilities.max_context_tokens = capabilities.max_context_tokens.or_else(|| {
        last_call
            .as_ref()
            .and_then(|call| call.advertised_context_tokens)
    });
    capabilities.max_output_tokens = capabilities.max_output_tokens.or_else(|| {
        last_call
            .as_ref()
            .and_then(|call| call.advertised_output_tokens)
    });
    let window = capabilities.max_context_tokens;
    let soft_limit =
        miniq_agent::effective_context_policy(&crate::turn::context_policy(), &capabilities)
            .soft_limit_tokens;
    let percent = window
        .map(|window| ((estimated as f64 / f64::from(window.max(1))) * 100.0).clamp(0.0, 100.0));
    to_value(json!({
        "estimatedTokens": estimated,
        "contextWindowTokens": window,
        "autoCompactTokens": soft_limit,
        "percentUsed": percent,
        "lastRequestTokens": last_call.as_ref().map(|call| call.estimated_input_tokens),
        "lastRequestActualTokens": recent_request
            .as_ref()
            .and_then(|usage| usage.actual_input_tokens),
        "recentRequest": recent_request,
        "categories": categories,
    }))
}

/// Split the request estimate across the categories the panel shows.
///
/// `conversation` is the remainder on purpose: it absorbs the per-message
/// overhead and the image-history projection, so the parts always add up to the
/// same total `estimatedTokens` reports.
fn category_usage(
    history: &[miniq_models::ChatMessage],
    tools: &[miniq_models::ToolSpec],
    estimated: usize,
) -> Value {
    let system = history
        .first()
        .map(|message| miniq_agent::estimate_text_tokens(&message.content))
        .unwrap_or_default();
    let skills = history
        .iter()
        .filter_map(|message| message.turn_skill_context.as_deref())
        .map(miniq_agent::estimate_text_tokens)
        .sum::<usize>();
    // `mcp_call` is the connector surface: its schema plus the servers it can
    // reach. Everything else is a native or plugin tool.
    let (mcp_specs, tool_specs) = tools
        .iter()
        .cloned()
        .partition::<Vec<_>, _>(|spec| spec.name == "mcp_call");
    let connectors = estimate_specs(&mcp_specs);
    let tool_tokens = estimate_specs(&tool_specs);
    let conversation = estimated.saturating_sub(system + skills + tool_tokens + connectors);
    json!([
        { "id": "system", "tokens": system },
        { "id": "tools", "tokens": tool_tokens },
        { "id": "conversation", "tokens": conversation },
        { "id": "connectors", "tokens": connectors },
        { "id": "skills", "tokens": skills },
    ])
}

fn estimate_specs(specs: &[miniq_models::ToolSpec]) -> usize {
    if specs.is_empty() {
        return 0;
    }
    serde_json::to_string(specs)
        .map(|json| miniq_agent::estimate_text_tokens(&json))
        .unwrap_or_default()
}

pub(super) fn reported_input_usage(
    protocol: Option<ApiProtocol>,
    usage: Option<&Value>,
) -> RecentRequestUsage {
    let Some(usage) = usage else {
        return RecentRequestUsage::default();
    };
    let field = |key| usage[key].as_u64();
    let anthropic = match protocol {
        Some(ApiProtocol::AnthropicMessages) => true,
        Some(ApiProtocol::ChatCompletions | ApiProtocol::Responses) => false,
        None | Some(ApiProtocol::Auto) => {
            usage.get("cache_read_input_tokens").is_some()
                || usage.get("cache_creation_input_tokens").is_some()
        }
    };
    if anthropic {
        let read = field("cache_read_input_tokens");
        // Anthropic counts non-cached input, writes and reads separately.
        // A missing component leaves the full input total unknown.
        let total = || {
            field("input_tokens")?
                .checked_add(field("cache_creation_input_tokens")?)?
                .checked_add(read?)
        };
        return RecentRequestUsage {
            actual_input_tokens: total(),
            cached_input_tokens: read,
        };
    }

    // OpenAI-compatible totals (including Grok, Gemini and DeepSeek) already
    // include cache hits. Gemini's native usage fields can also be forwarded.
    let gemini = usage
        .get("usageMetadata")
        .filter(|value| value.is_object())
        .unwrap_or(usage);
    let deepseek_hit = field("prompt_cache_hit_tokens");
    let deepseek_total = || deepseek_hit?.checked_add(field("prompt_cache_miss_tokens")?);
    let cached_detail = |path| usage.pointer(path).and_then(Value::as_u64);
    RecentRequestUsage {
        actual_input_tokens: field("input_tokens")
            .or_else(|| field("prompt_tokens"))
            .or_else(|| gemini["promptTokenCount"].as_u64())
            .or_else(deepseek_total),
        cached_input_tokens: cached_detail("/input_tokens_details/cached_tokens")
            .or_else(|| cached_detail("/prompt_tokens_details/cached_tokens"))
            .or(deepseek_hit)
            .or_else(|| gemini["cachedContentTokenCount"].as_u64()),
    }
}

#[cfg(test)]
mod metrics_tests;
