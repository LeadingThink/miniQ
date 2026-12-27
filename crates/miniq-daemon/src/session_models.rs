use std::sync::Arc;

use miniq_models::{ModelProvider, ProviderConfig};
use miniq_protocol::{ApiProtocol, ReasoningEffort, SessionModelSettings};
use sha2::{Digest, Sha256};

use crate::state::AppState;

pub(crate) const DEFAULT_MAIN_MODEL: &str = "gpt-6.3-astra";
const DEFAULT_SUBAGENT_MODEL: &str = DEFAULT_MAIN_MODEL;
pub(crate) const DEFAULT_SUBAGENT_REASONING_EFFORT: ReasoningEffort = ReasoningEffort::Medium;

pub(crate) fn apply_selection(config: &mut ProviderConfig, selection: &SessionModelSettings) {
    if let Some(model) = &selection.model {
        config.model = model.clone();
        config.api_protocol = selection.api_protocol;
    } else if selection.api_protocol != ApiProtocol::Auto {
        config.api_protocol = selection.api_protocol;
    }
    // An empty selection inherits the global configuration. Once a model or
    // protocol is selected, None explicitly means that provider's default.
    if selection.overrides_main_model() {
        config.reasoning_effort = selection.reasoning_effort;
    }
}

/// Only upgrade the former automatic preset for drafts. Existing sessions
/// continue to use their snapshots, as do explicitly saved pairs.
pub(crate) fn draft_selection(
    defaults: &crate::state::DaemonSettings,
    mut selection: SessionModelSettings,
) -> SessionModelSettings {
    if selection.subagent_model.is_some() {
        return selection;
    }
    let provider = defaults.provider.as_ref();
    let inherited = selection.model.is_none();
    let model = selection
        .model
        .as_deref()
        .or_else(|| provider.map(|p| p.model.as_str()));
    let automatic = selection.api_protocol == ApiProtocol::Auto
        && selection.reasoning_effort.is_none()
        && (!inherited
            || provider.is_some_and(|p| {
                p.api_protocol == ApiProtocol::Auto && p.reasoning_effort.is_none()
            }));
    if automatic
        && matches!(model, Some("gpt-6.2-sol" | DEFAULT_MAIN_MODEL))
        && defaults.subagent_model.is_none()
    {
        selection.model = Some(DEFAULT_MAIN_MODEL.into());
        selection.reasoning_effort = Some(ReasoningEffort::High);
    }
    selection.subagent_model = defaults.subagent_model.clone();
    selection.subagent_reasoning_effort = defaults.subagent_reasoning_effort;
    selection
}

pub(crate) fn child_model(selection: &SessionModelSettings) -> (&str, Option<ReasoningEffort>) {
    match selection.subagent_model.as_deref() {
        Some(id) => (id, selection.subagent_reasoning_effort),
        None => (
            DEFAULT_SUBAGENT_MODEL,
            Some(DEFAULT_SUBAGENT_REASONING_EFFORT),
        ),
    }
}

pub(crate) fn snapshot_selection(
    baseline: Option<ProviderConfig>,
    mut selection: SessionModelSettings,
) -> SessionModelSettings {
    // Persist resolved defaults so later default changes cannot move this session.
    if let Some(mut config) = baseline {
        apply_selection(&mut config, &selection);
        selection.model = Some(config.model);
        selection.api_protocol = config.api_protocol;
        selection.reasoning_effort = config.reasoning_effort;
    }
    selection
}

impl AppState {
    pub(crate) fn provider_config_for_session(
        &self,
        session_id: &str,
        model: Option<&str>,
    ) -> Result<Option<ProviderConfig>, miniq_memory::MemoryError> {
        // Read the provider and selection under the same lock used when changing defaults.
        let settings = self.settings.lock().unwrap();
        let selection = self.store.session_model_settings(session_id)?;
        let Some(mut config) = settings.provider.clone() else {
            return Ok(None);
        };
        apply_selection(&mut config, &selection);
        if let Some(model) = model {
            if config.model != model {
                config.model = model.to_owned();
                config.api_protocol = ApiProtocol::Auto;
                config.reasoning_effort = None;
            }
        }
        Ok(Some(config))
    }

    pub(crate) fn provider_config_for_agent(
        &self,
        session_id: &str,
        requested: Option<&str>,
    ) -> Result<Option<ProviderConfig>, miniq_memory::MemoryError> {
        let settings = self.settings.lock().unwrap();
        let selection = self.store.session_model_settings(session_id)?;
        let Some(mut config) = settings.provider.clone() else {
            return Ok(None);
        };
        let (child, effort) = child_model(&selection);
        let model = requested.unwrap_or(child);
        config.model = model.to_owned();
        config.api_protocol = ApiProtocol::Auto;
        config.reasoning_effort = if model == child { effort } else { None };
        Ok(Some(config))
    }

    pub(crate) fn provider_from_config(
        &self,
        config: Option<ProviderConfig>,
    ) -> Arc<dyn ModelProvider> {
        if let Some(provider) = &self.provider_override {
            return provider.clone();
        }
        match config {
            Some(config) => self.providers.get(config),
            None => Arc::new(crate::UnconfiguredProvider),
        }
    }
}

pub(crate) fn model_identity(config: Option<&ProviderConfig>) -> Option<String> {
    config.map(|config| {
        format!(
            "{:x}",
            Sha256::digest(
                serde_json::json!([
                    config.base_url,
                    config.api_key,
                    config.model,
                    config.api_protocol,
                    config.reasoning_effort
                ])
                .to_string()
            )
        )
    })
}

pub(crate) fn isolate_native_context(
    history: &mut [miniq_models::ChatMessage],
    previous: Option<&str>,
    current: Option<&str>,
) {
    if previous.is_some() && previous == current {
        return;
    }
    for message in history {
        message.provider_context = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use miniq_protocol::ReasoningEffort;

    #[test]
    fn explicit_model_does_not_inherit_a_different_models_protocol_or_effort() {
        let mut config = ProviderConfig {
            base_url: "https://test/v1".into(),
            api_key: "secret".into(),
            model: "gpt-5.6-sol".into(),
            api_protocol: ApiProtocol::Responses,
            reasoning_effort: Some(ReasoningEffort::High),
        };
        apply_selection(
            &mut config,
            &SessionModelSettings {
                model: Some("claude-sonnet-4.6".into()),
                ..Default::default()
            },
        );
        assert_eq!(config.model, "claude-sonnet-4.6");
        assert_eq!(config.api_protocol, ApiProtocol::Auto);
        assert_eq!(config.reasoning_effort, None);
        assert_eq!(config.api_key, "secret");
        assert!(!model_identity(Some(&config)).unwrap().contains("secret"));
    }

    #[test]
    fn child_defaults_are_independent_of_the_main_model() {
        let mut selection = SessionModelSettings {
            model: Some("custom-main".into()),
            reasoning_effort: Some(ReasoningEffort::High),
            ..Default::default()
        };
        assert_eq!(
            child_model(&selection),
            ("gpt-6.3-astra", Some(ReasoningEffort::Medium))
        );
        selection.subagent_model = Some("custom-child".into());
        assert_eq!(child_model(&selection), ("custom-child", None));
    }

    #[test]
    fn model_switch_drops_only_private_context_and_identity_never_stores_url_secrets() {
        use miniq_models::{ChatMessage, ProviderContext, ToolCallRequest};
        let mut answer = ChatMessage::assistant("visible evidence");
        answer.tool_calls.push(ToolCallRequest {
            id: "call".into(),
            name: "file_read".into(),
            arguments: serde_json::json!({"path":"README.md"}),
        });
        answer.provider_context = Some(ProviderContext {
            protocol: ApiProtocol::Responses,
            data: serde_json::json!({"encrypted":"private"}),
        });
        let mut history = vec![answer, ChatMessage::tool_result("call", "file evidence")];
        isolate_native_context(&mut history, Some("same"), Some("same"));
        assert!(history[0].provider_context.is_some());
        isolate_native_context(&mut history, Some("old"), Some("new"));
        assert!(history[0].provider_context.is_none());
        assert_eq!(history[0].content, "visible evidence");
        assert_eq!(history[0].tool_calls[0].id, "call");
        assert_eq!(history[1].content, "file evidence");
        let config = ProviderConfig {
            base_url: "https://user:password@test/v1?key=secret".into(),
            api_key: "private".into(),
            model: "custom".into(),
            api_protocol: ApiProtocol::Auto,
            reasoning_effort: None,
        };
        let identity = model_identity(Some(&config)).unwrap();
        assert_eq!(identity.len(), 64);
        assert!(!identity.contains("secret"));
        let mut rotated = config.clone();
        rotated.api_key = "different-account".into();
        assert_ne!(model_identity(Some(&rotated)), Some(identity));
    }

    #[test]
    fn changing_reasoning_effort_is_a_new_provider_identity() {
        let mut low = ProviderConfig {
            base_url: "https://test/v1".into(),
            api_key: "secret".into(),
            model: "claude-sonnet-4.6".into(),
            api_protocol: ApiProtocol::AnthropicMessages,
            reasoning_effort: Some(ReasoningEffort::Low),
        };
        let high = ProviderConfig {
            reasoning_effort: Some(ReasoningEffort::High),
            ..low.clone()
        };
        assert_ne!(model_identity(Some(&low)), model_identity(Some(&high)));
        low.reasoning_effort = None;
        assert_ne!(model_identity(Some(&low)), model_identity(Some(&high)));
    }
}
