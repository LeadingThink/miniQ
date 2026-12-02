use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApiProtocol {
    #[default]
    Auto,
    ChatCompletions,
    Responses,
    AnthropicMessages,
}

impl ApiProtocol {
    pub const ALL: &'static [Self] = &[Self::Auto, Self::ChatCompletions, Self::Responses, Self::AnthropicMessages];
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "自动",
            Self::ChatCompletions => "Chat Completions",
            Self::Responses => "Responses",
            Self::AnthropicMessages => "Anthropic Messages",
        }
    }
    pub fn from_label(label: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|value| value.label() == label)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelSettings {
    pub base_url: String,
    pub model: String,
    pub api_protocol: ApiProtocol,
    pub has_api_key: bool,
}

impl Default for ModelSettings {
    fn default() -> Self {
        Self { base_url: String::new(), model: String::new(), api_protocol: ApiProtocol::Auto, has_api_key: false }
    }
}

#[derive(Debug, Deserialize)]
struct SettingsResponse {
    provider: Option<ProviderResponse>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProviderResponse {
    base_url: String,
    model: String,
    api_protocol: ApiProtocol,
    has_api_key: bool,
}

#[derive(Debug, Deserialize)]
struct ModelsResponse {
    // gateway/session_model::catalog_for returns IDs, not upstream catalog objects.
    models: Vec<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderUpdate {
    pub base_url: String,
    pub model: String,
    pub api_protocol: ApiProtocol,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(rename = "clearApiKey")]
    pub clear_api_key: bool,
}

pub struct SavedSettings {
    pub settings: ModelSettings,
    session_failed: bool,
}

impl SavedSettings {
    /// settings.update returns the same safe snapshot as settings.get.
    pub fn from_response(value: Value) -> Result<Self, String> {
        Ok(Self { settings: ModelSettings::from_get(value)?, session_failed: false })
    }

    pub fn finish_session_update(mut self, result: Result<(), String>) -> Self {
        self.session_failed = result.is_err();
        self
    }

    pub fn message(&self) -> &'static str {
        if self.session_failed {
            "设置已保存，但当前会话未切换模型；请重试保存"
        } else {
            "设置已保存"
        }
    }
}

impl ModelSettings {
    pub fn session_update_params(&self, session_id: &str) -> Value {
        json!({
            "sessionId": session_id,
            "settings": { "model": self.model, "apiProtocol": self.api_protocol }
        })
    }

    pub fn from_get(value: Value) -> Result<Self, String> {
        let response: SettingsResponse =
            serde_json::from_value(value).map_err(|error| format!("设置响应格式错误：{error}"))?;
        Ok(response.provider.map_or_else(Self::default, |provider| Self {
            base_url: provider.base_url,
            model: provider.model,
            api_protocol: provider.api_protocol,
            has_api_key: provider.has_api_key,
        }))
    }

    pub fn validate(&self, original: &Self, api_key: &str, clear_api_key: bool) -> Result<ProviderUpdate, String> {
        let base_url = self.base_url.trim();
        let model = self.model.trim();
        if base_url.is_empty() {
            return Err("API 地址不能为空".into());
        }
        if !(base_url.starts_with("http://") || base_url.starts_with("https://")) {
            return Err("API 地址必须以 http:// 或 https:// 开头".into());
        }
        if model.is_empty() {
            return Err("模型不能为空".into());
        }
        let key = api_key.trim();
        if clear_api_key && !key.is_empty() {
            return Err("清除密钥与输入新密钥不能同时使用".into());
        }
        if original.has_api_key
            && !clear_api_key
            && key.is_empty()
            && original.base_url.trim().trim_end_matches('/') != base_url.trim_end_matches('/')
        {
            return Err("修改 API 地址时必须输入新密钥，或勾选清除密钥".into());
        }
        Ok(ProviderUpdate {
            base_url: base_url.into(),
            model: model.into(),
            api_protocol: self.api_protocol,
            api_key: (!key.is_empty()).then(|| key.into()),
            clear_api_key,
        })
    }

    pub fn update_params(&self, original: &Self, api_key: &str, clear_api_key: bool) -> Result<Value, String> {
        Ok(json!({ "provider": self.validate(original, api_key, clear_api_key)? }))
    }
}

pub fn models_from_response(value: Value) -> Result<Vec<String>, String> {
    serde_json::from_value::<ModelsResponse>(value)
        .map(|result| result.models)
        .map_err(|error| format!("模型列表格式错误：{error}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn save_response_is_the_authoritative_snapshot() {
        let response = json!({"provider":{"baseUrl":"https://actual/v1","model":"actual-model","apiProtocol":"responses","hasApiKey":true}});
        let saved = SavedSettings::from_response(response.clone()).unwrap();
        assert_eq!(saved.settings, ModelSettings::from_get(response).unwrap());
        assert_eq!(saved.message(), "设置已保存");
        assert_eq!(
            saved.settings.session_update_params("current-session"),
            json!({
                "sessionId":"current-session",
                "settings":{"model":"actual-model","apiProtocol":"responses"}
            })
        );
    }

    #[test]
    fn session_failure_keeps_saved_provider_snapshot() {
        let response = json!({"provider":{"baseUrl":"https://actual/v1","model":"new-model","apiProtocol":"chat_completions","hasApiKey":false}});
        let saved = SavedSettings::from_response(response.clone())
            .unwrap()
            .finish_session_update(Err("session missing".into()));
        assert_eq!(saved.settings, ModelSettings::from_get(response).unwrap());
        assert!(saved.message().contains("当前会话未切换"));
    }

    #[test]
    fn malformed_save_response_is_not_published_as_success() {
        assert!(SavedSettings::from_response(json!({"provider":{"model":"incomplete"}})).is_err());
        let saved = SavedSettings::from_response(json!({"provider":null})).unwrap().finish_session_update(Ok(()));
        assert_eq!(saved.settings, ModelSettings::default());
        assert_eq!(saved.message(), "设置已保存");
    }

    #[test]
    fn parses_secret_safe_settings() {
        let settings = ModelSettings::from_get(json!({"provider":{"baseUrl":"https://api.test/v1","model":"m","apiProtocol":"responses","hasApiKey":true}})).unwrap();
        assert_eq!(settings.api_protocol, ApiProtocol::Responses);
        assert!(settings.has_api_key);
    }
    #[test]
    fn address_change_requires_new_key() {
        let settings = ModelSettings {
            base_url: "https://old".into(),
            model: "m".into(),
            has_api_key: true,
            ..Default::default()
        };
        let draft = ModelSettings { base_url: "https://new".into(), ..settings.clone() };
        assert!(settings.validate(&settings, "", false).is_ok());
        assert!(draft.validate(&settings, "", false).is_err());
        assert!(draft.validate(&settings, "new", false).is_ok());
        assert!(draft.validate(&settings, "", true).is_ok());
        assert!(draft.validate(&settings, "new", true).is_err());
        let normalized = ModelSettings { base_url: " https://old/ ".into(), ..settings.clone() };
        assert!(normalized.validate(&settings, "", false).is_ok());
    }
    #[test]
    fn update_never_serializes_a_blank_secret() {
        let settings = ModelSettings { base_url: "https://api.test".into(), model: "m".into(), ..Default::default() };
        let value = settings.update_params(&settings, "", false).unwrap();
        assert!(value["provider"].get("apiKey").is_none());
        assert_eq!(value["provider"]["clearApiKey"], false);
        let value = settings.update_params(&settings, "", true).unwrap();
        assert_eq!(value["provider"]["clearApiKey"], true);
        assert!(value["provider"].get("apiKey").is_none());
    }

    #[test]
    fn same_address_model_change_preserves_saved_key_without_serializing_it() {
        let saved = ModelSettings {
            base_url: "https://api.test/v1".into(),
            model: "old-model".into(),
            has_api_key: true,
            ..Default::default()
        };
        let draft = ModelSettings { model: "new-model".into(), ..saved.clone() };
        let params = draft.update_params(&saved, "  ", false).unwrap();
        assert_eq!(params["provider"]["model"], "new-model");
        assert_eq!(params["provider"]["clearApiKey"], false);
        assert!(params["provider"].get("apiKey").is_none());
    }

    #[test]
    fn long_address_and_key_are_not_truncated() {
        let settings = ModelSettings {
            base_url: format!("https://api.test/{}", "a".repeat(5000)),
            model: "m".into(),
            ..Default::default()
        };
        let key = "k".repeat(6000);
        let value = settings.update_params(&ModelSettings::default(), &key, false).unwrap();
        assert_eq!(value["provider"]["baseUrl"], settings.base_url);
        assert_eq!(value["provider"]["apiKey"], key);
    }

    #[test]
    fn daemon_catalog_and_protocol_contract() {
        assert_eq!(models_from_response(json!({"models":["a","b"],"defaultModel":"a"})).unwrap(), vec!["a", "b"]);
        assert!(models_from_response(json!({"models":[{"id":"a"}]})).is_err());
        for (protocol, value) in
            ApiProtocol::ALL.iter().zip(["auto", "chat_completions", "responses", "anthropic_messages"])
        {
            assert_eq!(serde_json::to_value(protocol).unwrap(), json!(value));
            assert_eq!(serde_json::from_value::<ApiProtocol>(json!(value)).unwrap(), *protocol);
        }
        assert_eq!(ModelSettings::from_get(json!({"provider":null})).unwrap(), ModelSettings::default());
    }
}
