use crate::{preview::PreviewKind, rpc::SessionSummary};
use serde_json::Value;

/// UI-independent state for the native Win7 window.
#[derive(Default)]
pub struct ChatViewModel {
    pub sessions: Vec<SessionSummary>,
    pub active_session: Option<String>,
    pub messages: Vec<Value>,
    pub preview: Option<(String, PreviewKind)>,
    pub error: Option<String>,
}


