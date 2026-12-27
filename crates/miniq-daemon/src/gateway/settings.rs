use miniq_models::ApiProtocol;
use miniq_protocol::{ErrorCode, Event, RpcError, SessionModelSettings};
use serde::Deserialize;
use serde_json::{json, Value};

use super::common::params;
use crate::state::{AppState, ApprovalMode};

/// Explicit secret read for authenticated local clients. HostOnly rejects relay
/// callers, including host.call forwarding. A trusted desktop SSH connection
/// has no remote origin and reads the target daemon's key.
pub(super) fn provider_key(state: &AppState) -> Result<Value, RpcError> {
    let settings = state.settings.lock().unwrap();
    let api_key = settings
        .provider
        .as_ref()
        .map(|provider| provider.api_key.as_str())
        .filter(|key| !key.is_empty());
    Ok(json!({ "apiKey": api_key }))
}

/// Return UI-safe settings without exposing an API key.
pub(super) fn get(state: &AppState) -> Result<Value, RpcError> {
    let settings = state.settings.lock().unwrap().clone();
    let provider = settings.provider.as_ref().map(|provider| {
        json!({
            "baseUrl": provider.base_url,
            "model": provider.model,
            "reasoningEffort": provider.reasoning_effort,
            "subagentModel": settings.subagent_model,
            "subagentReasoningEffort": settings.subagent_reasoning_effort,
            "apiProtocol": provider.api_protocol,
            "hasApiKey": !provider.api_key.is_empty(),
        })
    });
    Ok(json!({
        "provider": provider,
        "approvalMode": settings.approval_mode,
        "remoteAccess": settings.remote_access,
        "remoteStatus": crate::remote::status(state),
        "turnEndedCommand": settings.turn_ended_command,
        "hooks": settings.hooks,
        "agentPreferences": settings.agent_preferences,
        "questionPreferences": settings.question_preferences,
        "instructions": settings.instructions,
    }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UpdateParams {
    #[serde(default)]
    provider: Option<ProviderUpdate>,
    #[serde(default)]
    approval_mode: Option<ApprovalMode>,
    #[serde(default)]
    remote_access: Option<RemoteAccessUpdate>,
    #[serde(default)]
    turn_ended_command: Option<Option<String>>,
    #[serde(default)]
    hooks: Option<Vec<crate::hooks::HookConfig>>,
    #[serde(default)]
    agent_preferences: Option<AgentPreferencesUpdate>,
    #[serde(default)]
    question_preferences: Option<QuestionPreferencesUpdate>,
    #[serde(default)]
    instructions: Option<InstructionSettingsUpdate>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InstructionSettingsUpdate {
    enabled: bool,
    max_bytes: usize,
    filenames: Vec<String>,
    project_root_markers: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AgentPreferencesUpdate {
    max_subagents: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct QuestionPreferencesUpdate {
    auto_continue_enabled: bool,
    question_timeout_minutes: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProviderUpdate {
    base_url: String,
    model: String,
    #[serde(default)]
    api_protocol: ApiProtocol,
    #[serde(default)]
    api_key: Option<String>,
    #[serde(default)]
    clear_api_key: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ModelsParams {
    base_url: String,
    #[serde(default)]
    api_key: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemoteAccessUpdate {
    enabled: bool,
    relay_url: String,
    device_name: String,
    /// Generate a new relay device id (fixes two hosts sharing a copied id).
    #[serde(default)]
    reset_device_id: bool,
}

pub(super) fn update(state: &AppState, raw: Option<Value>) -> Result<Value, RpcError> {
    let input: UpdateParams = params(raw)?;
    let mut settings = state.settings.lock().unwrap().clone();
    let provider_changed = input.provider.is_some();

    if let Some(provider) = input.provider {
        validate_provider(&provider)?;
        let existing_key = settings
            .provider
            .as_ref()
            .filter(|existing| {
                existing.base_url.trim_end_matches('/')
                    == provider.base_url.trim().trim_end_matches('/')
            })
            .map(|existing| existing.api_key.clone());
        let model = provider.model.trim();
        let reasoning_effort = match settings.provider.as_ref() {
            Some(previous) if previous.model == model => previous.reasoning_effort,
            _ if model == crate::session_models::DEFAULT_MAIN_MODEL => {
                Some(miniq_protocol::ReasoningEffort::High)
            }
            _ => None,
        };
        settings.provider = Some(miniq_models::ProviderConfig {
            base_url: provider.base_url.trim().to_string(),
            api_key: if provider.clear_api_key {
                String::new()
            } else {
                merged_key(provider.api_key, existing_key)
            },
            model: model.to_string(),
            api_protocol: provider.api_protocol,
            reasoning_effort,
        });
    }
    if let Some(mode) = input.approval_mode {
        settings.approval_mode = mode;
    }
    if let Some(remote) = input.remote_access {
        validate_remote(&remote)?;
        let device_id = if remote.reset_device_id {
            crate::remote::new_device_id()
        } else {
            settings.remote_access.device_id.clone()
        };
        settings.remote_access = crate::remote::RemoteAccessSettings {
            enabled: remote.enabled,
            relay_url: remote.relay_url.trim().to_string(),
            device_name: remote.device_name.trim().to_string(),
            device_id,
        };
    }
    if let Some(command) = input.turn_ended_command {
        let command = command.unwrap_or_default();
        if command.chars().count() > 4000 {
            return Err(RpcError::new(
                ErrorCode::InvalidParams,
                "turnEndedCommand is too long",
            ));
        }
        settings.turn_ended_command = (!command.trim().is_empty()).then_some(command);
    }
    if let Some(hooks) = input.hooks {
        crate::hooks::validate(&hooks)
            .map_err(|error| RpcError::new(ErrorCode::InvalidParams, error))?;
        settings.hooks = hooks;
    }
    if let Some(preferences) = input.agent_preferences {
        if !(1..=crate::state::MAX_SUBAGENTS_LIMIT).contains(&preferences.max_subagents) {
            return Err(RpcError::new(
                ErrorCode::InvalidParams,
                format!(
                    "agentPreferences.maxSubagents must be between 1 and {}",
                    crate::state::MAX_SUBAGENTS_LIMIT
                ),
            ));
        }
        settings.agent_preferences.max_subagents = preferences.max_subagents;
    }
    if let Some(preferences) = input.question_preferences {
        if !(crate::state::MIN_QUESTION_TIMEOUT_MINUTES
            ..=crate::state::MAX_QUESTION_TIMEOUT_MINUTES)
            .contains(&preferences.question_timeout_minutes)
        {
            return Err(RpcError::new(
                ErrorCode::InvalidParams,
                format!(
                    "questionPreferences.questionTimeoutMinutes must be between {} and {}",
                    crate::state::MIN_QUESTION_TIMEOUT_MINUTES,
                    crate::state::MAX_QUESTION_TIMEOUT_MINUTES
                ),
            ));
        }
        settings.question_preferences.question_timeout_minutes =
            preferences.question_timeout_minutes;
        settings.question_preferences.auto_continue_enabled = preferences.auto_continue_enabled;
    }
    if let Some(instructions) = input.instructions {
        validate_instructions(&instructions)?;
        settings.instructions = crate::instructions::InstructionSettings {
            enabled: instructions.enabled,
            filenames: instructions
                .filenames
                .into_iter()
                .map(|name| name.trim().to_string())
                .filter(|name| !name.is_empty())
                .collect(),
            max_bytes: instructions.max_bytes,
            project_root_markers: instructions
                .project_root_markers
                .into_iter()
                .map(|marker| marker.trim().to_string())
                .filter(|marker| !marker.is_empty())
                .collect(),
        };
    }

    let global_model = provider_changed
        .then(|| settings.provider.as_ref())
        .flatten()
        .map(|provider| SessionModelSettings {
            model: Some(provider.model.clone()),
            api_protocol: provider.api_protocol,
            reasoning_effort: provider.reasoning_effort,
            subagent_model: settings.subagent_model.clone(),
            subagent_reasoning_effort: settings.subagent_reasoning_effort,
        });
    state
        .update_settings(settings)
        .map_err(|error| RpcError::new(ErrorCode::InternalError, error))?;
    // Open conversations and empty drafts re-read the inherited default model.
    if let Some(settings) = global_model {
        state.emit(Event::GlobalModelSettingsChanged { settings });
    }
    get(state)
}

pub(super) async fn models(state: &AppState, raw: Option<Value>) -> Result<Value, RpcError> {
    let input: ModelsParams = params(raw)?;
    let base_url = input.base_url.trim();
    let saved = state.settings.lock().unwrap().provider.clone();
    let api_key = input
        .api_key
        .filter(|key| !key.trim().is_empty())
        .map(|key| key.trim().to_string())
        .or_else(|| {
            saved
                .as_ref()
                .filter(|provider| {
                    provider.base_url.trim_end_matches('/') == base_url.trim_end_matches('/')
                })
                .map(|provider| provider.api_key.clone())
        })
        .unwrap_or_default();
    let config = miniq_models::ProviderConfig {
        base_url: base_url.to_string(),
        api_key,
        model: saved.map(|provider| provider.model).unwrap_or_default(),
        api_protocol: ApiProtocol::Auto,
        reasoning_effort: None,
    };
    super::session_model::catalog_for(&config).await
}

const MAX_INSTRUCTION_BYTES: usize = 1_048_576;

fn validate_instructions(update: &InstructionSettingsUpdate) -> Result<(), RpcError> {
    if update.max_bytes > MAX_INSTRUCTION_BYTES {
        return Err(RpcError::new(
            ErrorCode::InvalidParams,
            format!("instructions.maxBytes must not exceed {MAX_INSTRUCTION_BYTES}"),
        ));
    }
    if update.enabled && update.max_bytes == 0 {
        return Err(RpcError::new(
            ErrorCode::InvalidParams,
            "instructions.maxBytes must be greater than 0 while instructions are enabled",
        ));
    }
    if update.filenames.len() > 16 {
        return Err(RpcError::new(
            ErrorCode::InvalidParams,
            "instructions.filenames accepts at most 16 entries",
        ));
    }
    for name in &update.filenames {
        let name = name.trim();
        // A filename must stay a filename: discovery never resolves a path.
        if name.contains(['/', '\\', ':']) || name == "." || name == ".." {
            return Err(RpcError::new(
                ErrorCode::InvalidParams,
                format!("instructions.filenames entry is not a plain filename: {name}"),
            ));
        }
    }
    Ok(())
}

fn validate_remote(remote: &RemoteAccessUpdate) -> Result<(), RpcError> {
    if remote.device_name.trim().is_empty() {
        return Err(RpcError::new(
            ErrorCode::InvalidParams,
            "remote deviceName must not be empty",
        ));
    }
    if remote.device_name.trim().chars().count() > 80 {
        return Err(RpcError::new(
            ErrorCode::InvalidParams,
            "remote deviceName must not exceed 80 characters",
        ));
    }
    let url = url::Url::parse(remote.relay_url.trim())
        .map_err(|_| RpcError::new(ErrorCode::InvalidParams, "remote relayUrl is invalid"))?;
    if !matches!(url.scheme(), "ws" | "wss") {
        return Err(RpcError::new(
            ErrorCode::InvalidParams,
            "remote relayUrl must use ws or wss",
        ));
    }
    Ok(())
}

fn validate_provider(provider: &ProviderUpdate) -> Result<(), RpcError> {
    if provider.clear_api_key
        && provider
            .api_key
            .as_ref()
            .is_some_and(|key| !key.trim().is_empty())
    {
        return Err(RpcError::new(
            ErrorCode::InvalidParams,
            "clearApiKey cannot be combined with a new key",
        ));
    }
    if provider.base_url.trim().is_empty() || provider.model.trim().is_empty() {
        return Err(RpcError::new(
            ErrorCode::InvalidParams,
            "provider baseUrl and model must not be empty",
        ));
    }
    let url = url::Url::parse(provider.base_url.trim())
        .map_err(|_| RpcError::new(ErrorCode::InvalidParams, "provider baseUrl is invalid"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(RpcError::new(
            ErrorCode::InvalidParams,
            "provider baseUrl must use http or https",
        ));
    }
    Ok(())
}

fn merged_key(new_key: Option<String>, existing: Option<String>) -> String {
    match new_key {
        Some(key) if !key.trim().is_empty() => key.trim().to_string(),
        _ => existing.unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> AppState {
        AppState::new(
            miniq_memory::Store::open_in_memory().unwrap(),
            "fixture".into(),
            std::sync::Arc::new(miniq_models::mock::MockProvider::new(Vec::new())),
        )
    }

    #[test]
    fn agent_preferences_are_persisted_and_range_checked() {
        let state = state();
        assert_eq!(get(&state).unwrap()["agentPreferences"]["maxSubagents"], 8);
        let updated = update(
            &state,
            Some(json!({"agentPreferences": {"maxSubagents": 12}})),
        )
        .unwrap();
        assert_eq!(updated["agentPreferences"]["maxSubagents"], 12);
        for invalid in [0, 33] {
            assert!(update(
                &state,
                Some(json!({"agentPreferences": {"maxSubagents": invalid}})),
            )
            .is_err());
        }
    }

    #[test]
    fn question_timeout_is_persisted_and_range_checked() {
        let state = state();
        assert_eq!(
            get(&state).unwrap()["questionPreferences"]["autoContinueEnabled"],
            false
        );
        let legacy: crate::state::DaemonSettings =
            serde_json::from_value(json!({"questionPreferences": {"questionTimeoutMinutes": 10}}))
                .unwrap();
        assert!(!legacy.question_preferences.auto_continue_enabled);
        assert_eq!(
            get(&state).unwrap()["questionPreferences"]["questionTimeoutMinutes"],
            3
        );
        let updated = update(
            &state,
            Some(json!({"questionPreferences": {"autoContinueEnabled": true, "questionTimeoutMinutes": 10}})),
        )
        .unwrap();
        assert_eq!(updated["questionPreferences"]["questionTimeoutMinutes"], 10);
        assert_eq!(updated["questionPreferences"]["autoContinueEnabled"], true);
        for invalid in [2, 31] {
            assert!(update(
                &state,
                Some(json!({"questionPreferences": {"autoContinueEnabled": false, "questionTimeoutMinutes": invalid}})),
            )
            .is_err());
        }
        assert_eq!(
            get(&state).unwrap()["questionPreferences"]["questionTimeoutMinutes"],
            10
        );
        assert_eq!(
            get(&state).unwrap()["questionPreferences"]["autoContinueEnabled"],
            true
        );
        let disabled = update(
            &state,
            Some(json!({"questionPreferences": {
                "autoContinueEnabled": false, "questionTimeoutMinutes": 10
            }})),
        )
        .unwrap();
        assert_eq!(
            disabled["questionPreferences"]["autoContinueEnabled"],
            false
        );
    }

    #[tokio::test]
    async fn provider_key_is_explicit_local_only_and_absent_from_public_settings() {
        use miniq_protocol::RpcRequest;

        let state = AppState::new(
            miniq_memory::Store::open_in_memory().unwrap(),
            "fixture".into(),
            std::sync::Arc::new(miniq_models::mock::MockProvider::new(Vec::new())),
        );
        let read = || RpcRequest::new("key", "settings.providerKey", None);
        let response = crate::gateway::dispatch(&state, read()).await;
        assert_eq!(response.result, Some(json!({"apiKey": null})));
        for key in ["", "fixture-provider-secret"] {
            state.settings.lock().unwrap().provider = Some(miniq_models::ProviderConfig {
                base_url: "https://fixture.test/v1".into(),
                api_key: key.into(),
                model: "fixture".into(),
                api_protocol: ApiProtocol::Auto,
                reasoning_effort: None,
            });
            // Trusted desktop SSH bridge requests also arrive without a remote origin.
            let response = crate::gateway::dispatch(&state, read()).await;
            assert_eq!(
                response.result,
                Some(json!({"apiKey": (!key.is_empty()).then_some(key)}))
            );
            for origin in ["remote", "remote:phone"] {
                for request in [
                    read(),
                    RpcRequest::new(
                        "key",
                        "host.call",
                        Some(json!({
                            "hostId": "unconnected-fixture", "method": "settings.providerKey"
                        })),
                    ),
                ] {
                    let response =
                        crate::gateway::dispatch(&state, request.with_origin(Some(origin.into())))
                            .await;
                    assert!(response.result.is_none());
                    let error = response.error.unwrap();
                    assert_eq!(error.code, ErrorCode::Unauthorized as i64);
                    assert_eq!(error.data.as_ref().unwrap()["code"], "REMOTE_FORBIDDEN");
                    assert_eq!(error.data.as_ref().unwrap()["reason"], "host_only");
                    assert!(!serde_json::to_string(&error)
                        .unwrap()
                        .contains("fixture-provider-secret"));
                }
            }
            for method in ["settings.get", "settings.schema"] {
                let response =
                    crate::gateway::dispatch(&state, RpcRequest::new("public", method, None)).await;
                let value = response.result.unwrap();
                assert!(!value.to_string().contains("fixture-provider-secret"));
                assert!(!value.to_string().contains("\"apiKey\""));
            }
        }
    }

    #[test]
    fn endpoint_changes_never_reuse_another_endpoints_key_and_logout_clears_it() {
        let state = AppState::new(
            miniq_memory::Store::open_in_memory().unwrap(),
            "fixture".into(),
            std::sync::Arc::new(miniq_models::mock::MockProvider::new(Vec::new())),
        );
        update(&state, Some(json!({"provider":{"baseUrl":"https://one.test/v1","model":"fixture","apiKey":"secret"}}))).unwrap();
        update(
            &state,
            Some(json!({"provider":{"baseUrl":"https://one.test/v1/","model":"new"}})),
        )
        .unwrap();
        assert_eq!(
            state
                .settings
                .lock()
                .unwrap()
                .provider
                .as_ref()
                .unwrap()
                .api_key,
            "secret"
        );
        update(
            &state,
            Some(json!({"provider":{"baseUrl":"https://two.test/v1","model":"fixture"}})),
        )
        .unwrap();
        assert!(state
            .settings
            .lock()
            .unwrap()
            .provider
            .as_ref()
            .unwrap()
            .api_key
            .is_empty());
        update(&state, Some(json!({"provider":{"baseUrl":"https://two.test/v1","model":"fixture","apiKey":"new-secret"}}))).unwrap();
        let result = update(&state, Some(json!({"provider":{"baseUrl":"https://two.test/v1","model":"fixture","clearApiKey":true}}))).unwrap();
        assert_eq!(result["provider"]["hasApiKey"], false);
        assert!(state
            .settings
            .lock()
            .unwrap()
            .provider
            .as_ref()
            .unwrap()
            .api_key
            .is_empty());
        assert!(update(&state, Some(json!({"provider":{"baseUrl":"https://two.test/v1","model":"fixture","apiKey":"conflict","clearApiKey":true}}))).is_err());
    }

    #[test]
    fn provider_validation_requires_an_http_url() {
        for base_url in ["not-a-url", "ftp://models.test/v1"] {
            let result = validate_provider(&ProviderUpdate {
                base_url: base_url.to_string(),
                model: "model".to_string(),
                api_protocol: ApiProtocol::Auto,
                api_key: None,
                clear_api_key: false,
            });
            assert!(result.is_err(), "{base_url} should be rejected");
        }
    }

    #[test]
    fn remote_validation_enforces_the_relay_name_limit() {
        let result = validate_remote(&RemoteAccessUpdate {
            enabled: true,
            relay_url: "wss://relay.test/ws".to_string(),
            device_name: "x".repeat(81),
            reset_device_id: false,
        });
        assert!(result.is_err());
    }

    #[test]
    fn api_keys_are_trimmed_without_erasing_the_saved_key() {
        assert_eq!(
            merged_key(Some("  new-key  ".to_string()), Some("old-key".to_string())),
            "new-key"
        );
        assert_eq!(
            merged_key(Some("  ".to_string()), Some("old-key".to_string())),
            "old-key"
        );
    }

    #[tokio::test]
    async fn model_catalog_uses_unsaved_url_and_reuses_its_saved_key() {
        use axum::{routing::get as route, Json, Router};
        let app = Router::new().route(
            "/v1/models",
            route(|headers: axum::http::HeaderMap| async move {
                assert_eq!(headers["authorization"], "Bearer secret");
                Json(json!({"data":[{"id":"zeta","model_type":"chat"},{"id":"alpha","model_type":"chat"},{"id":"gpt-image-2","model_type":"image"}]}))
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        let state = AppState::new(
            miniq_memory::Store::open_in_memory().unwrap(),
            "fixture".into(),
            std::sync::Arc::new(miniq_models::mock::MockProvider::new(Vec::new())),
        );
        state.settings.lock().unwrap().provider = Some(miniq_models::ProviderConfig {
            base_url: format!("http://{address}"),
            api_key: "secret".into(),
            model: "current".into(),
            api_protocol: ApiProtocol::Auto,
            reasoning_effort: None,
        });

        let result = models(
            &state,
            Some(json!({"baseUrl": format!("http://{address}/")})),
        )
        .await
        .unwrap();
        assert_eq!(result["models"], json!(["alpha", "zeta"]));
        assert!(!result.to_string().contains("secret"));
        server.abort();
    }
}

/// Startup settings diagnostics (plan §4.6): `{loadError?: {path,error,backupPath?}}`.
pub(super) fn status(state: &AppState) -> Result<Value, RpcError> {
    let failure = state.settings_load_error.lock().unwrap().clone();
    let backup_available = state
        .settings_path
        .as_ref()
        .is_some_and(|path| crate::state::settings_last_backup(path).is_file());
    let mut result = json!({ "backupAvailable": backup_available });
    if let Some(failure) = failure {
        result["loadError"] = json!(failure);
    }
    Ok(result)
}

pub(super) fn restore_backup(state: &AppState) -> Result<Value, RpcError> {
    state
        .restore_settings_backup()
        .map_err(|error| RpcError::new(ErrorCode::InternalError, error))?;
    status(state)
}

/// `hooks.list`: configured lifecycle hooks and whether the flag is on.
pub(super) fn hooks_list(state: &AppState) -> Result<Value, RpcError> {
    Ok(crate::hooks::list_view(state))
}

pub(super) fn features_get(state: &AppState) -> Result<Value, RpcError> {
    let features = state.settings.lock().unwrap().features.clone();
    Ok(json!({ "features": features }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FeaturesSetParams {
    features: crate::features::FeatureFlagsPatch,
}

pub(super) fn features_set(state: &AppState, raw: Option<Value>) -> Result<Value, RpcError> {
    let input: FeaturesSetParams = params(raw)?;
    let mut settings = state.settings.lock().unwrap().clone();
    input.features.apply(&mut settings.features);
    state
        .update_settings(settings)
        .map_err(|error| RpcError::new(ErrorCode::InternalError, error))?;
    features_get(state)
}
