//! Provider-facing chat types and the `ModelProvider` trait.

use std::{fmt, pin::Pin};

use async_trait::async_trait;
use futures_util::Stream;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

pub use miniq_protocol::{ApiProtocol, ReasoningEffort};

#[derive(Debug, Error)]
pub enum ProviderError {
    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("provider returned {status}: {body}")]
    Api {
        status: u16,
        body: String,
        retry_after: Option<std::time::Duration>,
    },
    #[error("temporary provider error: {0}")]
    Transient(String),
    #[error("provider returned an empty completion")]
    EmptyResponse,
    #[error("provider refused the request (stop_reason=refusal); unchanged requests will not be retried")]
    Refusal,
    #[error("invalid response: {0}")]
    InvalidResponse(String),
    #[error("provider stopped because the output token limit was reached{0}")]
    OutputLimitReached(OutputTokenUsage),
    #[error("provider context window was exceeded")]
    ContextWindowExceeded,
    #[error("模型请求体过大（request too large）。请减少图片或附件数量，或先提取字幕/文本再分析；相同请求不会自动重试。")]
    RequestTooLarge {
        bytes: Option<u64>,
        limit: Option<u64>,
    },
    #[error("provider stream ended before a terminal event")]
    IncompleteStream,
    #[error("tool call {tool} ended with incomplete JSON arguments: {detail}")]
    IncompleteToolArguments { tool: String, detail: String },
    #[error("cannot encode image attachment {path}: {detail}")]
    Attachment { path: String, detail: String },
    #[error("configuration error: {0}")]
    Config(String),
}

impl ProviderError {
    pub(crate) fn output_limit() -> Self {
        Self::OutputLimitReached(OutputTokenUsage::default())
    }

    pub(crate) fn output_limit_from_response(response: &Value) -> Self {
        Self::OutputLimitReached(OutputTokenUsage {
            input_tokens: response
                .pointer("/usage/input_tokens")
                .and_then(Value::as_u64),
            output_tokens: response
                .pointer("/usage/output_tokens")
                .and_then(Value::as_u64),
            reasoning_tokens: response
                .pointer("/usage/output_tokens_details/reasoning_tokens")
                .and_then(Value::as_u64),
        })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OutputTokenUsage {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub reasoning_tokens: Option<u64>,
}

impl fmt::Display for OutputTokenUsage {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let fields = [
            self.input_tokens
                .map(|value| format!("input_tokens={value}")),
            self.output_tokens
                .map(|value| format!("output_tokens={value}")),
            self.reasoning_tokens
                .map(|value| format!("reasoning_tokens={value}")),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>();
        if fields.is_empty() {
            Ok(())
        } else {
            write!(formatter, " (provider usage: {})", fields.join(", "))
        }
    }
}

pub(crate) fn indicates_context_window_overflow(detail: &str) -> bool {
    let detail = detail.to_ascii_lowercase();
    detail.contains("context_length_exceeded")
        || detail.contains("context window")
        || detail.contains("maximum context length")
        || detail.contains("model_context_window_exceeded")
        || detail.contains("input is too long")
        || detail.contains("input exceeds")
        // Anthropic Messages API rejects an oversized prompt with
        // "prompt is too long: 1166919 tokens > 1000000 maximum" and no other
        // marker, so this shape must also trigger local compaction.
        || detail.contains("prompt is too long")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatRole {
    System,
    User,
    Assistant,
    Tool,
}

/// One message in the provider conversation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: ChatRole,
    pub content: String,
    /// Advisory skill matches for this user message, frozen with its history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_skill_context: Option<String>,
    /// User attachments or trusted tool observations, read at request encoding.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub images: Vec<ChatImage>,
    /// Audio observations (for example video soundtrack slices), encoded natively
    /// for audio-capable protocols.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audios: Vec<ChatAudio>,
    /// Local visual evidence catalog. Never serialized into provider requests.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub image_archive: Vec<ArchivedImage>,
    /// Local working memory, excluded from every provider wire encoding.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub working_memory: Option<WorkingMemory>,
    /// Set on `Tool` messages: which call this result answers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    /// Set on `Assistant` messages that requested tool calls.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCallRequest>,
    /// Provider-native assistant output that must be replayed verbatim on a
    /// later model step (for example reasoning or signed thinking blocks).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_context: Option<ProviderContext>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProviderContext {
    pub protocol: ApiProtocol,
    pub data: Value,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorkingMemory {
    pub results: Vec<ArchivedToolResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchivedToolResult {
    pub id: String,
    pub tool: String,
    pub arguments: Value,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatImage {
    pub path: String,
    pub mime_type: String,
    #[serde(default)]
    pub detail: ImageDetail,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatAudio {
    pub path: String,
    pub mime_type: String,
    /// Container format hint (for example `"wav"` or `"mp3"`).
    pub format: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// A stable reference to original pixels and every distinct recorded source.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArchivedImage {
    pub id: String,
    pub image: ChatImage,
    pub sources: Vec<ArchivedImageSource>,
    /// Position in the most recent user attachment batch, retained across compaction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_user_reference: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ArchivedImageSource {
    pub role: ChatRole,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    pub image_index: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    /// Complete tool or user content, including page numbers and observation metadata.
    pub source_content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_arguments: Option<Value>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageDetail {
    #[default]
    Auto,
    High,
    /// Preserve the original file, but send a bounded preview to the model.
    /// This local policy is encoded as `high` in provider requests.
    Preview,
}

impl ImageDetail {
    pub fn wire_detail(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::High | Self::Preview => "high",
        }
    }

    /// Expected model input dimensions; never upscale or alter screenshot coordinates.
    pub fn target_dimensions(self, width: u32, height: u32) -> (u32, u32) {
        if self != Self::Preview || width == 0 || height == 0 {
            return (width, height);
        }
        let scale = 1.0_f64
            .min(2048.0 / f64::from(width))
            .min(2048.0 / f64::from(height))
            .min((2_500_000.0 / (f64::from(width) * f64::from(height))).sqrt());
        (
            ((f64::from(width) * scale).floor() as u32).max(1),
            ((f64::from(height) * scale).floor() as u32).max(1),
        )
    }
}

impl ChatMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self::plain(ChatRole::System, content)
    }
    pub fn user(content: impl Into<String>) -> Self {
        Self::plain(ChatRole::User, content)
    }
    pub fn assistant(content: impl Into<String>) -> Self {
        Self::plain(ChatRole::Assistant, content)
    }
    pub fn tool_result(tool_call_id: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::Tool,
            content: content.into(),
            turn_skill_context: None,
            images: Vec::new(),
            audios: Vec::new(),
            image_archive: Vec::new(),
            working_memory: None,
            tool_call_id: Some(tool_call_id.into()),
            tool_calls: Vec::new(),
            provider_context: None,
        }
    }
    fn plain(role: ChatRole, content: impl Into<String>) -> Self {
        Self {
            role,
            content: content.into(),
            turn_skill_context: None,
            images: Vec::new(),
            audios: Vec::new(),
            image_archive: Vec::new(),
            working_memory: None,
            tool_call_id: None,
            tool_calls: Vec::new(),
            provider_context: None,
        }
    }
}

/// A tool call the model asked for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCallRequest {
    pub id: String,
    pub name: String,
    /// Parsed JSON arguments.
    pub arguments: Value,
}

/// Tool made available to the model.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    /// JSON Schema of the input object.
    pub parameters: Value,
}

#[derive(Debug, Clone)]
pub struct CompletionRequest {
    /// Responses server-side compaction trigger, derived from the input budget.
    /// Other wire protocols ignore this optional setting.
    pub context_compact_threshold: Option<u32>,
    /// Local diagnostics only; adapters never encode this in model input.
    pub trace: miniq_protocol::ModelCallTrace,
    pub messages: Vec<ChatMessage>,
    pub tools: Vec<ToolSpec>,
    pub temperature: Option<f32>,
    /// Optional caller override. `None` preserves the protocol/provider's
    /// native output policy instead of converting a model capability into a
    /// request parameter.
    pub max_output_tokens: Option<u32>,
}

/// Limits and protocol preference advertised by the configured model endpoint.
/// Missing limits remain unknown rather than being replaced with guessed values.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelCapabilities {
    pub preferred_api_protocol: Option<ApiProtocol>,
    /// Protocols the gateway says this model can actually route. A preferred
    /// route can be unavailable on one upstream channel.
    pub supported_api_protocols: Option<Vec<ApiProtocol>>,
    pub max_output_tokens: Option<u32>,
    pub max_context_tokens: Option<u32>,
    pub reasoning_efforts: Option<Vec<ReasoningEffort>>,
}

/// Streamed provider output.
#[derive(Debug, Clone, PartialEq)]
pub enum ChatDelta {
    /// Transport diagnostic: arrival of the first complete SSE data event.
    /// Its monotonic timestamp is captured before decoder/channel processing.
    FirstEvent(std::time::Instant),
    /// Incremental assistant text.
    Text(String),
    /// Provider-exposed thinking text or reasoning summary, separate from the answer.
    Reasoning(String),
    /// A complete tool call request (providers accumulate fragments before
    /// emitting this).
    ToolCall(ToolCallRequest),
    /// Complete provider-native assistant output for lossless replay.
    Context(ProviderContext),
    /// Provider-reported identity, usage and terminal reason; never model input.
    ResponseInfo(miniq_protocol::ProviderResponseInfo),
    /// Stream finished normally.
    Finished,
}

pub type DeltaStream = Pin<Box<dyn Stream<Item = Result<ChatDelta, ProviderError>> + Send>>;

/// Provider configuration for OpenAI-compatible endpoints.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderConfig {
    pub base_url: String,
    #[serde(default)]
    pub api_key: String,
    pub model: String,
    #[serde(default)]
    pub api_protocol: ApiProtocol,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<ReasoningEffort>,
}

impl ProviderConfig {
    /// Load from `MINIQ_BASE_URL` / `MINIQ_API_KEY` / `MINIQ_MODEL`.
    pub fn from_env() -> Result<Self, ProviderError> {
        let base_url = std::env::var("MINIQ_BASE_URL")
            .map_err(|_| ProviderError::Config("MINIQ_BASE_URL is not set".into()))?;
        let model = std::env::var("MINIQ_MODEL")
            .map_err(|_| ProviderError::Config("MINIQ_MODEL is not set".into()))?;
        let api_key = std::env::var("MINIQ_API_KEY").unwrap_or_default();
        let api_protocol = std::env::var("MINIQ_API_PROTOCOL")
            .ok()
            .map(|value| ApiProtocol::parse(&value))
            .transpose()
            .map_err(ProviderError::Config)?
            .unwrap_or_default();
        Ok(Self {
            base_url,
            api_key,
            model,
            api_protocol,
            reasoning_effort: None,
        })
    }
}

#[async_trait]
pub trait ModelProvider: Send + Sync {
    /// Request settings without credentials or prompt content.
    async fn execution_info(
        &self,
        _max_output_tokens: Option<u32>,
    ) -> Result<Option<miniq_protocol::ModelExecutionInfo>, ProviderError> {
        Ok(None)
    }

    /// Stream a completion. The stream ends with `ChatDelta::Finished`.
    async fn stream_complete(
        &self,
        request: CompletionRequest,
    ) -> Result<DeltaStream, ProviderError>;

    /// Fetch model limits without starting a completion. Providers that do
    /// not expose metadata return an empty capability set.
    async fn capabilities(&self) -> ModelCapabilities {
        ModelCapabilities::default()
    }

    /// Allow the agent to overlap eligible read-only tools with model output.
    fn prefers_streaming_tools(&self) -> bool {
        false
    }

    /// Human-readable provider identity for logs and settings.
    fn describe(&self) -> String;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_context_overflow_from_common_provider_shapes() {
        for detail in [
            "Your input exceeds the context window of this model.",
            r#"{"error":{"code":"context_length_exceeded"}}"#,
            "maximum context length is 100000 tokens",
            "model_context_window_exceeded",
            "prompt is too long: 1166919 tokens > 1000000 maximum",
        ] {
            assert!(matches!(
                ProviderError::from_stream_error("provider error", &Value::String(detail.into())),
                ProviderError::ContextWindowExceeded
            ));
        }
    }

    #[test]
    fn anthropic_prompt_length_rejection_is_context_overflow() {
        let error = ProviderError::from_api_response(
            400,
            r#"{"type":"error","error":{"type":"invalid_request_error","message":"prompt is too long: 1166919 tokens > 1000000 maximum"}}"#
                .into(),
            None,
        );
        assert!(matches!(error, ProviderError::ContextWindowExceeded));
    }

    #[test]
    fn preserves_unrelated_api_errors() {
        let error = ProviderError::from_api_response(429, "rate limited".into(), None);
        assert!(matches!(error, ProviderError::Api { status: 429, .. }));
    }
}
