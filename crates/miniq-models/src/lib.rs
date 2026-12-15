//! miniq-models: LLM provider adapters.
//!
//! Providers only turn a chat request into a stream of deltas. They never
//! execute tools; tool calls are parsed and dispatched by the agent runtime.

mod anthropic;
mod audio;
mod compat_schema;
mod configured;
mod error;
mod gemini_schema;
mod image;
mod image_upload;
mod media_upload;
mod memory_context;
pub use memory_context::{strip_memory_archive, strip_memory_payloads};
mod openai;
mod provider;
mod reasoning;
mod request_attachments;
mod request_body;
mod request_budget;
mod response_info;
pub use miniq_protocol::{ModelCallPurpose, ModelCallTrace};
mod responses;
mod responses_computer;
mod responses_request;
mod sse;

pub use anthropic::AnthropicProvider;
pub use compat_schema::compatible_tool_schema;
pub use configured::{infer_protocol, ConfiguredProvider};
pub use image::{
    decode_static_image, estimated_prompt_tokens, load_static_image, read_image_bytes,
    validate_image_path,
};
pub use media_upload::{provider_media_uploader, ProviderMediaReference, ProviderMediaUploader};
pub use openai::OpenAiCompatProvider;
pub use provider::{
    ApiProtocol, ArchivedImage, ArchivedImageSource, ArchivedToolResult, ChatAudio, ChatDelta,
    ChatImage, ChatMessage, ChatRole, CompletionRequest, DeltaStream, ImageDetail,
    ModelCapabilities, ModelProvider, OutputTokenUsage, ProviderConfig, ProviderContext,
    ProviderError, ToolCallRequest, ToolSpec, WorkingMemory,
};
pub use reasoning::{is_claude_model, reasoning_efforts};
pub use request_body::ModelFirstRequest;
pub use responses::ResponsesProvider;

/// Separates the stable base prompt from the turn-specific context sections.
pub const SYSTEM_CONTEXT_SECTION_PREFIX: &str = "\n\n<context section=\"";

pub mod mock;

#[cfg(test)]
mod configured_budget_tests;

#[cfg(test)]
mod configured_protocol_tests;

#[cfg(test)]
mod request_wire_tests;
