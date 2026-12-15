//! miniq-agent: the turn runner.
//!
//! Orchestrates one agent turn: stream model output, forward text deltas,
//! dispatch tool calls to a [`ToolExecutor`], feed results back to the model
//! and repeat until the model answers without tool calls.
//!
//! Persistence and real tool execution live behind the `ToolExecutor`
//! implementation supplied by the daemon. Historical image availability is
//! checked read-only during archive recalls and context summarization. Providers
//! handle unreadable attachment fields when serializing a request.

use async_trait::async_trait;
mod checkpoint;
mod completion_check;
mod context;
mod context_sections;
mod image_history_tool;
mod loop_guard;
mod missing_images;
mod response_language;
mod retry;
mod streaming_reads;
mod tool_batch;
mod tool_history;
mod visual_history;

pub use checkpoint::{CheckpointStore, InterimKind, TurnCheckpoint};

pub use context::{
    compact_history, estimate_request_tokens, estimate_text_tokens, estimate_tokens,
    ContextOutcome, ContextPolicy,
};

pub use context_sections::{
    truncate_to_budget, truncation_marker, ContextSource, ContextState, Section,
    SectionFingerprint, SectionId,
};

use futures_util::StreamExt;
use miniq_models::{
    ChatDelta, ChatMessage, CompletionRequest, ModelCapabilities, ModelProvider, ProviderError,
    ToolCallRequest, ToolSpec,
};
use serde_json::Value;
use std::time::Instant;
use thiserror::Error;
use tokio_util::sync::CancellationToken;

#[derive(Debug, Error)]
pub enum AgentError {
    #[error("provider error: {0}")]
    Provider(#[from] miniq_models::ProviderError),
    #[error("turn cancelled")]
    Cancelled,
    #[error("agent exhausted its configured budget of {steps} model steps")]
    StepLimitExceeded { steps: usize },
    #[error("任务仍未完成，已达到自动续跑上限（{continuations} 次）；已保留执行记录")]
    CompletionCheckLimitExceeded { continuations: usize },
    #[error("agent repeated the same tool batch {repetitions} times")]
    RepeatedToolLoop { repetitions: usize },
    #[error("failed to persist turn context: {0}")]
    Checkpoint(String),
    #[error("自动重试已停止（{attempts}/{max_attempts} 次）：{reason}。最后错误：{last_error}")]
    ModelRetryStopped {
        attempts: usize,
        max_attempts: usize,
        reason: String,
        last_error: String,
    },
}

#[derive(Debug, Clone)]
pub struct RetryAttempt {
    pub attempt: usize,
    pub max_attempts: usize,
    /// Safe category text, never a raw provider body or URL.
    pub reason: Option<String>,
}

/// Events surfaced to the caller while a turn runs.
#[derive(Debug)]
pub enum AgentEvent {
    /// Incremental assistant text.
    TextDelta(String),
    ReasoningDelta(String),
    ReasoningReplaced(String),
    /// Replace uncommitted output when retrying an interrupted model response.
    TextReplaced(String),
    /// Drain preceding deltas before the host commits a visible segment.
    Flush(tokio::sync::oneshot::Sender<()>),
    /// The current segment is committed; subsequent deltas start a new segment.
    TextCommitted,
    ModelRequestStarted {
        step: usize,
        retry: Option<RetryAttempt>,
    },
    ModelResponseStarted {
        step: usize,
        retry: Option<RetryAttempt>,
    },
    ModelRetryScheduled {
        step: usize,
        attempt: usize,
        max_attempts: usize,
        delay_ms: u64,
        reason: String,
    },
    ContextCompacted {
        estimated_tokens_before: usize,
        estimated_tokens_after: usize,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolExecutionMode {
    Sequential,
    Parallel,
}

fn is_stream_placeholder(text: &str) -> bool {
    let trimmed = text.trim();
    !trimmed.is_empty()
        && trimmed.chars().count() <= 3
        && trimmed
            .chars()
            .all(|character| matches!(character, '.' | '…' | '⋯'))
}

async fn append_text_delta(
    state: &mut checkpoint::RunState,
    text: &mut String,
    started_text_segment: &mut bool,
    events: &tokio::sync::mpsc::Sender<AgentEvent>,
    delta: String,
) {
    if delta.is_empty() {
        return;
    }
    *started_text_segment = true;
    text.push_str(&delta);
    state.partial_text.push_str(&delta);
    state.streamed_text.push_str(&delta);
    let _ = events.send(AgentEvent::TextDelta(delta)).await;
}

/// Per-request context used to compute a turn's effective tool set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TurnToolCtx {
    /// 1-based model step within the current turn.
    pub step: usize,
}

/// Host-owned bookkeeping offered in the existing completion review request.
/// The executor must restrict changes to the captured plan and reject task actions.
pub struct CompletionReview<'a> {
    pub instructions: String,
    pub executor: Box<dyn ToolExecutor + 'a>,
}

/// Executes tool calls on behalf of the agent. Implementations own risk
/// evaluation, approval, persistence and audit.
#[async_trait]
pub trait ToolExecutor: Send + Sync {
    /// Tool specs advertised to the model.
    fn specs(&self) -> Vec<ToolSpec>;

    /// Effective tool specs for one model request of a turn. The runner calls
    /// this before every provider request so tools unlocked or disabled
    /// mid-turn (for example via `tool_search`) are reflected immediately.
    fn specs_for(&self, _ctx: &TurnToolCtx) -> Vec<ToolSpec> {
        self.specs()
    }

    /// Enable semantic completion review only for an explicit task owner.
    /// Ordinary tool conversations finish when the model stops calling tools.
    fn should_verify_completion(&self) -> bool {
        false
    }

    fn completion_review(&self) -> Option<CompletionReview<'_>> {
        None
    }

    /// Parallel calls can overlap adjacent parallel calls. Sequential calls
    /// are barriers: all preceding calls finish before one starts, and later
    /// calls start only after it finishes. Unknown/mutating tools stay serial.
    fn execution_mode(&self, _call: &ToolCallRequest) -> ToolExecutionMode {
        ToolExecutionMode::Sequential
    }

    /// Prepare an already-authorized, side-effect-free repository read. `None`
    /// closes early dispatch for the response. Preparation itself must not
    /// dispatch anything, and the future must never seek approval or run hooks.
    fn prepare_streaming_read(
        &self,
        _call: &ToolCallRequest,
    ) -> Option<futures_util::future::BoxFuture<'_, Result<Value, AgentError>>> {
        None
    }

    /// Stable semantic identity used by repeated-call protection. Executors
    /// that accept provider-native aliases should normalize them here.
    fn call_fingerprint(&self, call: &ToolCallRequest) -> String {
        serde_json::to_string(&(&call.name, &call.arguments)).unwrap_or_default()
    }

    /// True only when a successful, side-effect-free blocking wait returned
    /// with its owned task still pending. Errors and completed tasks must not
    /// bypass repeated-call protection.
    fn is_pending_wait(&self, _call: &ToolCallRequest, _output: &Value) -> bool {
        false
    }

    fn result_images(
        &self,
        _call: &ToolCallRequest,
        _output: &Value,
    ) -> Vec<miniq_models::ChatImage> {
        Vec::new()
    }

    fn result_audios(
        &self,
        _call: &ToolCallRequest,
        _output: &Value,
    ) -> Vec<miniq_models::ChatAudio> {
        Vec::new()
    }

    /// Hosts audit the runner's read-only history tools through their
    /// normal session/agent event channel. References are resolved by the
    /// runner from this conversation only, never from model-supplied paths.
    async fn record_history_read(
        &self,
        _call: &ToolCallRequest,
        _output: &Value,
    ) -> Result<(), AgentError> {
        Ok(())
    }

    /// Called when the model produced a final answer without tool calls.
    /// Hosts that own unfinished work started by this turn (for example
    /// background child agents) may wait for it and return an instruction;
    /// the runner then records the answer as interim and continues the turn
    /// instead of reporting completion. `None` lets the turn finish.
    async fn completion_gate(&self, _cancel: &CancellationToken) -> Option<String> {
        None
    }

    /// Execute one call and return a structured result. Tool errors may be
    /// returned as `Err`; the runner records them as a failed tool result so
    /// the model can react without discarding earlier successful calls.
    /// `Cancelled` remains turn-fatal.
    async fn execute(&self, call: &ToolCallRequest) -> Result<Value, AgentError>;
}

/// A no-tool executor for plain chat turns.
pub struct NoTools;

#[async_trait]
impl ToolExecutor for NoTools {
    fn specs(&self) -> Vec<ToolSpec> {
        Vec::new()
    }
    async fn execute(&self, _call: &ToolCallRequest) -> Result<Value, AgentError> {
        Ok(serde_json::json!({
            "error": "no tools are available in this session"
        }))
    }
}

#[derive(Debug)]
pub struct TurnOutcome {
    /// Final assistant text (last model message without tool calls).
    pub final_text: String,
    pub reasoning: String,
    /// Full provider-facing transcript appended during this turn (assistant
    /// tool-call messages and tool results), excluding the incoming history.
    pub appended: Vec<ChatMessage>,
    /// Provider transcript after any mid-turn compaction, including the final
    /// assistant message.
    pub provider_history: Vec<ChatMessage>,
}

#[derive(Debug, Clone)]
pub struct RunLimits {
    pub purpose: miniq_models::ModelCallPurpose,
    pub checkpoint: Option<std::sync::Arc<dyn CheckpointStore>>,
    /// Optional per-turn model-step budget. Interactive and delegated turns
    /// have no fixed ceiling; explicitly bounded callers can supply one.
    pub max_steps: Option<usize>,
    pub repeated_tool_batch_limit: usize,
    pub max_model_retries: usize,
    /// Read-only completion review for interactive or delegated task turns.
    /// Internal jobs and callers without task ownership leave this disabled.
    pub verify_completion: bool,
    pub context_policy: ContextPolicy,
}

impl Default for RunLimits {
    fn default() -> Self {
        Self {
            purpose: miniq_models::ModelCallPurpose::Task,
            checkpoint: None,
            max_steps: None,
            repeated_tool_batch_limit: 4,
            max_model_retries: 10,
            verify_completion: false,
            context_policy: ContextPolicy::default(),
        }
    }
}

pub fn effective_context_policy(
    configured: &ContextPolicy,
    capabilities: &ModelCapabilities,
) -> ContextPolicy {
    let mut policy = configured.clone();
    if let Some(context_window) = capabilities.max_context_tokens {
        // Match Codex's model-derived default: compact at 90% of the raw
        // context window. The advertised output limit is a maximum completion
        // ceiling, not an input reservation; subtracting it here can trigger
        // compaction around 50% for models with large output limits.
        let provider_compaction_limit =
            usize::try_from(u64::from(context_window).saturating_mul(9) / 10).unwrap_or(usize::MAX);
        if provider_compaction_limit > 0 {
            // The built-in 64k value is a fallback for providers that do not
            // report a window. An explicit fixed policy remains a
            // caller-owned ceiling.
            policy.soft_limit_tokens = if configured.auto_limit {
                provider_compaction_limit
            } else {
                policy.soft_limit_tokens.min(provider_compaction_limit)
            };
        }
    }
    policy
}

async fn recover_context_overflow(
    provider: &dyn ModelProvider,
    history: &mut Vec<ChatMessage>,
    tools: &[ToolSpec],
    policy: &ContextPolicy,
    max_model_retries: usize,
    events: &tokio::sync::mpsc::Sender<AgentEvent>,
    cancel: &CancellationToken,
) -> Result<bool, AgentError> {
    let before = estimate_request_tokens(history, tools);
    if before <= 1 {
        return Ok(false);
    }
    let mut recovery_policy = policy.clone();
    recovery_policy.soft_limit_tokens = recovery_policy
        .soft_limit_tokens
        .min(before.saturating_mul(2) / 3);
    let outcome = compact_history(
        provider,
        history.clone(),
        tools,
        &recovery_policy,
        max_model_retries,
        events,
        cancel,
    )
    .await?;
    let reduced = outcome.estimated_tokens_after < before;
    *history = outcome.messages;
    Ok(reduced)
}

/// Run one turn to completion.
pub async fn run_turn(
    provider: &dyn ModelProvider,
    executor: &dyn ToolExecutor,
    history: Vec<ChatMessage>,
    events: tokio::sync::mpsc::Sender<AgentEvent>,
    cancel: CancellationToken,
) -> Result<TurnOutcome, AgentError> {
    run_turn_with_limits(
        provider,
        executor,
        history,
        events,
        cancel,
        RunLimits::default(),
    )
    .await
}

#[tracing::instrument(name = "agent_run", skip_all, fields(purpose = ?limits.purpose))]
pub async fn run_turn_with_limits(
    provider: &dyn ModelProvider,
    executor: &dyn ToolExecutor,
    history: Vec<ChatMessage>,
    events: tokio::sync::mpsc::Sender<AgentEvent>,
    cancel: CancellationToken,
    limits: RunLimits,
) -> Result<TurnOutcome, AgentError> {
    let mut state = checkpoint::RunState::new(history);
    let turn_started = Instant::now();
    tracing::info!("agent turn started");
    let result = run_turn_inner(provider, executor, &mut state, events, cancel, &limits).await;
    tracing::info!(
        elapsed_ms = turn_started.elapsed().as_millis() as u64,
        success = result.is_ok(),
        "agent turn finished"
    );
    if result.is_err() {
        state.save(&limits, true).await?;
    }
    result
}

async fn run_turn_inner(
    provider: &dyn ModelProvider,
    executor: &dyn ToolExecutor,
    state: &mut checkpoint::RunState,
    events: tokio::sync::mpsc::Sender<AgentEvent>,
    cancel: CancellationToken,
    limits: &RunLimits,
) -> Result<TurnOutcome, AgentError> {
    let image_executor = image_history_tool::ImageHistoryExecutor::new(executor, &state.history);
    let history_executor = tool_history::ToolHistoryExecutor::new(
        &image_executor,
        limits.purpose == miniq_models::ModelCallPurpose::Task,
    );
    let executor = &history_executor;
    let capabilities = provider.capabilities().await;
    let mut steps = 0;
    let mut loop_guard = loop_guard::LoopGuard::default();
    let mut completion_check = completion_check::CompletionCheck::default();

    loop {
        if cancel.is_cancelled() {
            return Err(AgentError::Cancelled);
        }
        if limits.max_steps.is_some_and(|max_steps| steps >= max_steps) {
            return Err(AgentError::StepLimitExceeded { steps });
        }
        steps += 1;
        let step_started = Instant::now();
        image_executor.sync(&mut state.history);
        // Recomputed per request: the effective set may change mid-turn.
        let tools = executor.specs_for(&TurnToolCtx { step: steps });
        let mut context_policy = effective_context_policy(&limits.context_policy, &capabilities);
        context_policy.soft_limit_tokens =
            context_policy
                .soft_limit_tokens
                .saturating_sub(response_language::token_overhead(
                    &state.history,
                    limits.purpose,
                ));
        tracing::info!(
            step = steps,
            elapsed_ms = step_started.elapsed().as_millis() as u64,
            "agent tool specs and visual context prepared"
        );
        let context_started = Instant::now();
        let context = compact_history(
            provider,
            state.history.clone(),
            &tools,
            &context_policy,
            limits.max_model_retries,
            &events,
            &cancel,
        )
        .await?;
        tracing::info!(
            step = steps,
            elapsed_ms = context_started.elapsed().as_millis() as u64,
            history_messages = state.history.len(),
            request_tokens_before = context.estimated_tokens_before,
            request_tokens_after = context.estimated_tokens_after,
            compacted = context.compacted,
            tools = tools.len(),
            "agent context prepared"
        );
        state.history = context.messages;
        history_executor.sync(&state.history);

        let mut retries = retry::ModelRetries::new(limits.max_model_retries);
        let mut placeholder_recovery_used = false;
        let (text, tool_calls, provider_context, early_results) = loop {
            if !state.reasoning.is_empty() {
                state.reasoning.clear();
                let _ = events
                    .send(AgentEvent::ReasoningReplaced(String::new()))
                    .await;
            }
            state.partial_text.clear();
            let committed_text = state.streamed_text.clone();
            let mut request_messages = response_language::request_messages(
                &image_executor.messages(&state.history),
                limits.purpose,
            );
            if placeholder_recovery_used {
                request_messages.push(ChatMessage::system(
                    "上一轮只返回了占位省略号。请根据已完成工具结果直接给出简短最终总结，不要输出省略号占位。",
                ));
            }
            let request = CompletionRequest {
                context_compact_threshold: (limits.purpose == miniq_models::ModelCallPurpose::Task
                    && !tools.iter().any(|tool| {
                        matches!(
                            tool.name.as_str(),
                            "memory_read" | "memory_search" | "memory_project_read"
                        )
                    }))
                .then_some(
                    context_policy
                        .soft_limit_tokens
                        .min(u32::MAX as usize)
                        .max(1) as u32,
                ),
                trace: miniq_models::ModelCallTrace {
                    purpose: limits.purpose,
                    step: Some(steps),
                    attempt: retries.attempts + 1,
                },
                messages: request_messages,
                tools: tools.clone(),
                temperature: None,
                max_output_tokens: None,
            };
            let _ = events
                .send(AgentEvent::ModelRequestStarted {
                    step: steps,
                    retry: retries.progress(),
                })
                .await;
            // Race the provider call against cancellation so an interrupt
            // takes effect while connecting or waiting for the first byte.
            tracing::info!(
                step = steps,
                attempt = retries.attempts + 1,
                messages = request.messages.len(),
                tools = request.tools.len(),
                "model request dispatching"
            );
            let request_started = Instant::now();
            let stream = tokio::select! {
                _ = cancel.cancelled() => return Err(AgentError::Cancelled),
                stream = provider.stream_complete(request) => stream,
            };
            let mut stream = match stream {
                Ok(stream) => stream,
                Err(ProviderError::ContextWindowExceeded) if retries.available() => {
                    if !recover_context_overflow(
                        provider,
                        &mut state.history,
                        &tools,
                        &context_policy,
                        limits.max_model_retries,
                        &events,
                        &cancel,
                    )
                    .await?
                    {
                        return Err(AgentError::Provider(ProviderError::ContextWindowExceeded));
                    }
                    retries.attempts += 1;
                    continue;
                }
                Err(error) => {
                    tracing::warn!(
                        step = steps,
                        retry = retries.attempts,
                        elapsed_ms = request_started.elapsed().as_millis() as u64,
                        retryable = error.is_retryable(),
                        "model request failed before stream"
                    );
                    if retries.wait(&error, steps, &events, &cancel).await? {
                        continue;
                    }
                    return Err(AgentError::Provider(error));
                }
            };
            let _ = events
                .send(AgentEvent::ModelResponseStarted {
                    step: steps,
                    retry: retries.progress(),
                })
                .await;

            let mut text = String::new();
            let mut tool_calls: Vec<ToolCallRequest> = Vec::new();
            let mut provider_context = None;
            let mut started_text_segment = false;
            // Gemini-compatible gateways sometimes emit a short placeholder
            // before a tool call. Hold it until the turn type is known.
            let mut deferred_placeholder = String::new();
            let mut stream_error = None;
            let mut stream_finished = false;
            let mut early = streaming_reads::StreamingReads::new(
                provider.prefers_streaming_tools()
                    && retries.attempts == 0
                    && loop_guard.allows_early_execution(limits.repeated_tool_batch_limit),
            );

            loop {
                let delta = tokio::select! {
                    biased;
                    _ = cancel.cancelled() => break,
                    _ = early.progress(), if early.has_pending() => continue,
                    delta = stream.next() => delta,
                };
                let Some(delta) = delta else {
                    if early.admitted() {
                        stream_error = Some(ProviderError::IncompleteStream);
                    }
                    break;
                };
                let delta = match delta {
                    Ok(delta) => delta,
                    Err(error) => {
                        stream_error = Some(error);
                        break;
                    }
                };
                match delta {
                    ChatDelta::Reasoning(delta) => {
                        if !delta.is_empty() {
                            state.reasoning.push_str(&delta);
                            let _ = events.send(AgentEvent::ReasoningDelta(delta)).await;
                        }
                    }
                    ChatDelta::FirstEvent(observed) => {
                        tracing::info!(
                            step = steps,
                            attempt = retries.attempts + 1,
                            elapsed_ms = observed
                                .saturating_duration_since(request_started)
                                .as_millis() as u64,
                            first_event_queue_delay_ms = observed.elapsed().as_millis() as u64,
                            "model first event received"
                        );
                    }
                    ChatDelta::Text(t) => {
                        if t.is_empty() {
                            continue;
                        }
                        if text.is_empty() {
                            let candidate = format!("{deferred_placeholder}{t}");
                            if candidate.chars().count() <= 3 && is_stream_placeholder(&candidate) {
                                deferred_placeholder = candidate;
                                continue;
                            }
                        }
                        if !deferred_placeholder.is_empty() {
                            let placeholder = std::mem::take(&mut deferred_placeholder);
                            append_text_delta(
                                state,
                                &mut text,
                                &mut started_text_segment,
                                &events,
                                placeholder,
                            )
                            .await;
                        }
                        append_text_delta(state, &mut text, &mut started_text_segment, &events, t)
                            .await;
                    }
                    ChatDelta::ToolCall(call) => {
                        deferred_placeholder.clear();
                        early.offer(executor, &call);
                        tool_calls.push(call);
                    }
                    ChatDelta::Context(context) => provider_context = Some(context),
                    ChatDelta::ResponseInfo(_) => {}
                    ChatDelta::Finished => {
                        stream_finished = true;
                        break;
                    }
                }
            }
            drop(stream);
            tracing::info!(
                step = steps,
                elapsed_ms = request_started.elapsed().as_millis() as u64,
                attempt = retries.attempts + 1,
                stream_failed = stream_error.is_some(),
                response_text_bytes = text.len(),
                tool_calls = tool_calls.len(),
                "model response stream finished"
            );
            let early_results = early.finish(executor, &tool_calls).await;
            if !stream_finished && cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            if let Some(error) = stream_error {
                if cancel.is_cancelled() || early_results.1 {
                    return Err(AgentError::Cancelled);
                }
                if text.is_empty()
                    && tool_calls.is_empty()
                    && provider_context.is_none()
                    && retries.available()
                {
                    if matches!(&error, ProviderError::ContextWindowExceeded) {
                        if !recover_context_overflow(
                            provider,
                            &mut state.history,
                            &tools,
                            &context_policy,
                            limits.max_model_retries,
                            &events,
                            &cancel,
                        )
                        .await?
                        {
                            return Err(AgentError::Provider(error));
                        }
                        retries.attempts += 1;
                        continue;
                    }
                }
                // Only tentative reads may have run. Discard their results and
                // use the normal batch path on retry so changed call order is respected.
                if retries.wait(&error, steps, &events, &cancel).await? {
                    if state.streamed_text != committed_text {
                        state.streamed_text = committed_text;
                        let _ = events
                            .send(AgentEvent::TextReplaced(state.streamed_text.clone()))
                            .await;
                    }
                    continue;
                }
                return Err(AgentError::Provider(error));
            }
            if !deferred_placeholder.is_empty() && tool_calls.is_empty() {
                append_text_delta(
                    state,
                    &mut text,
                    &mut started_text_segment,
                    &events,
                    std::mem::take(&mut deferred_placeholder),
                )
                .await;
            }
            let delivered_media = has_delivered_media(&state.appended);
            if text.is_empty()
                && tool_calls.is_empty()
                && provider_context.is_none()
                && state.reasoning.is_empty()
                && !delivered_media
                && retries
                    .wait(&ProviderError::EmptyResponse, steps, &events, &cancel)
                    .await?
            {
                continue;
            }
            if tool_calls.is_empty() && text.trim().is_empty() && !delivered_media {
                return Err(ProviderError::InvalidResponse(format!(
                    "provider returned an empty completion after {} attempts",
                    retries.attempts + 1
                ))
                .into());
            }
            // Some OpenAI-compatible Gemini gateways return an ellipsis as
            // the entire response after a tool round. Treat that as empty
            // and retry, while preserving a deliberate ellipsis in a normal
            // conversation with no preceding tool round.
            let has_tool_round = state
                .appended
                .iter()
                .any(|message| !message.tool_calls.is_empty());
            if tool_calls.is_empty() && has_tool_round && is_stream_placeholder(&text) {
                if !placeholder_recovery_used {
                    placeholder_recovery_used = true;
                    if retries
                        .wait(&ProviderError::EmptyResponse, steps, &events, &cancel)
                        .await?
                    {
                        state.streamed_text = committed_text;
                        let _ = events
                            .send(AgentEvent::TextReplaced(state.streamed_text.clone()))
                            .await;
                        continue;
                    }
                }
                return Err(ProviderError::InvalidResponse(
                    "provider returned only a placeholder after tool execution".into(),
                )
                .into());
            }
            break (text, tool_calls, provider_context, early_results);
        };

        if tool_calls.is_empty() {
            let mut instruction = executor.completion_gate(&cancel).await;
            if instruction.is_none()
                && limits.verify_completion
                && limits.purpose == miniq_models::ModelCallPurpose::Task
                && completion_check.tools_executed
                && executor.should_verify_completion()
            {
                instruction = completion_check
                    .instruction(
                        provider,
                        executor,
                        &image_executor.messages(&state.history),
                        &text,
                        &provider_context,
                        steps,
                        &cancel,
                    )
                    .await?;
                if instruction.is_some() {
                    completion_check.record_continuation()?;
                }
            }
            if cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            if let Some(instruction) = instruction {
                state.partial_text.clear();
                if !text.trim().is_empty() {
                    let mut assistant = ChatMessage::assistant(text);
                    assistant.provider_context = provider_context;
                    state.history.push(assistant.clone());
                    state.appended.push(assistant);
                    context::native::compact_native_history(&mut state.history, &tools, &events)
                        .await;
                }
                let instruction = ChatMessage::user(instruction);
                state.history.push(instruction.clone());
                state.appended.push(instruction);
                state
                    .commit_interim(limits, &events, InterimKind::Continuation)
                    .await?;
                state.save(limits, false).await?;
                continue;
            }
            let mut provider_history = state.history.clone();
            let mut assistant = ChatMessage::assistant(text.clone());
            assistant.provider_context = provider_context;
            provider_history.push(assistant);
            context::native::compact_native_history(&mut provider_history, &tools, &events).await;
            return Ok(TurnOutcome {
                final_text: text,
                reasoning: state.reasoning.clone(),
                appended: state.appended.clone(),
                provider_history,
            });
        }

        let batch_fingerprint = tool_calls
            .iter()
            .map(|call| executor.call_fingerprint(call))
            .collect::<Vec<_>>()
            .join("\n");
        let verdict = loop_guard.check(&batch_fingerprint, limits.repeated_tool_batch_limit);
        if let loop_guard::Verdict::Stop { repetitions } = verdict {
            return Err(AgentError::RepeatedToolLoop { repetitions });
        }

        // Record the assistant message that requested the calls.
        state.partial_text.clear();
        let assistant_msg = ChatMessage {
            role: miniq_models::ChatRole::Assistant,
            content: text,
            turn_skill_context: None,
            images: Vec::new(),
            audios: Vec::new(),
            image_archive: Vec::new(),
            working_memory: None,
            tool_call_id: None,
            tool_calls: tool_calls.clone(),
            provider_context,
        };
        state.history.push(assistant_msg.clone());
        state.appended.push(assistant_msg);
        context::native::compact_native_history(&mut state.history, &tools, &events).await;

        if let loop_guard::Verdict::Warn { repetitions } = verdict {
            // Answer every call without executing it so the model can change
            // approach instead of losing the whole turn.
            let warnings: Vec<_> = tool_calls
                .iter()
                .map(|call| loop_guard::warning_result(call, repetitions))
                .collect();
            state.history.extend(warnings.iter().cloned());
            state.appended.extend(warnings);
            state
                .commit_interim(limits, &events, InterimKind::Commentary)
                .await?;
            state.save(limits, false).await?;
            continue;
        }

        let tool_started = Instant::now();
        tracing::info!(
            step = steps,
            tool_calls = tool_calls.len(),
            "tool batch started"
        );
        tool_batch::execute(
            executor,
            &tool_calls,
            state,
            limits,
            &cancel,
            &events,
            early_results,
        )
        .await?;
        completion_check.tools_executed = true;
        tracing::info!(
            step = steps,
            elapsed_ms = tool_started.elapsed().as_millis() as u64,
            tool_calls = tool_calls.len(),
            total_step_ms = step_started.elapsed().as_millis() as u64,
            "tool batch finished"
        );
        let results = &state.history[state.history.len() - tool_calls.len()..];
        loop_guard.record_batch(executor, &tool_calls, batch_fingerprint, results);
    }
}

fn has_delivered_media(messages: &[ChatMessage]) -> bool {
    let media_call_ids = messages
        .iter()
        .flat_map(|message| &message.tool_calls)
        .filter(|call| matches!(call.name.as_str(), "generate_image" | "edit_image"))
        .map(|call| call.id.as_str())
        .collect::<std::collections::HashSet<_>>();
    messages.iter().any(|message| {
        message
            .tool_call_id
            .as_deref()
            .is_some_and(|id| media_call_ids.contains(id))
            && serde_json::from_str::<Value>(&message.content)
                .ok()
                .and_then(|output| {
                    output
                        .get("path")
                        .and_then(Value::as_str)
                        .map(str::to_owned)
                })
                .is_some_and(|path| !path.trim().is_empty())
    })
}

#[cfg(test)]
mod observation_tests;

#[cfg(test)]
mod image_history_wire_tests;

#[cfg(test)]
mod pending_wait_tests;
#[cfg(test)]
mod run_limits_tests;

#[cfg(test)]
mod checkpoint_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::stream;
    use miniq_models::mock::MockProvider;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    struct TestExecutor;

    #[async_trait]
    impl ToolExecutor for TestExecutor {
        fn specs(&self) -> Vec<ToolSpec> {
            vec![ToolSpec {
                name: "continue_work".to_string(),
                description: "Continue the test task".to_string(),
                parameters: serde_json::json!({ "type": "object" }),
            }]
        }

        async fn execute(&self, call: &ToolCallRequest) -> Result<Value, AgentError> {
            Ok(serde_json::json!({ "completed": call.id }))
        }
    }

    struct ImageExecutor;

    #[async_trait]
    impl ToolExecutor for ImageExecutor {
        fn specs(&self) -> Vec<ToolSpec> {
            vec![ToolSpec {
                name: "generate_image".to_string(),
                description: "Generate an image".to_string(),
                parameters: serde_json::json!({ "type": "object" }),
            }]
        }

        async fn execute(&self, _call: &ToolCallRequest) -> Result<Value, AgentError> {
            Ok(serde_json::json!({
                "kind": "image",
                "path": "D:\\test\\generated.png"
            }))
        }
    }

    fn tool_turn(index: usize) -> Vec<ChatDelta> {
        vec![ChatDelta::ToolCall(ToolCallRequest {
            id: format!("call-{index}"),
            name: "continue_work".to_string(),
            arguments: serde_json::json!({"index": index}),
        })]
    }

    struct GatedExecutor {
        pending: std::sync::atomic::AtomicUsize,
    }

    #[async_trait]
    impl ToolExecutor for GatedExecutor {
        fn specs(&self) -> Vec<ToolSpec> {
            Vec::new()
        }

        async fn completion_gate(&self, _cancel: &CancellationToken) -> Option<String> {
            use std::sync::atomic::Ordering;
            (self
                .pending
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                .is_ok())
            .then(|| "children still running; collect results".to_string())
        }

        async fn execute(&self, call: &ToolCallRequest) -> Result<Value, AgentError> {
            Ok(serde_json::json!({ "completed": call.id }))
        }
    }

    #[tokio::test]
    async fn completion_gate_keeps_turn_running_until_released() {
        let provider = MockProvider::new(vec![
            vec![ChatDelta::Text("interim done".into())],
            vec![ChatDelta::Text("really done".into())],
        ]);
        let executor = GatedExecutor {
            pending: std::sync::atomic::AtomicUsize::new(1),
        };
        let (events, _receiver) = tokio::sync::mpsc::channel(32);
        let outcome = run_turn(
            &provider,
            &executor,
            Vec::new(),
            events,
            CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(outcome.final_text, "really done");
        assert_eq!(outcome.appended.len(), 2);
        assert_eq!(outcome.appended[0].content, "interim done");
        assert!(outcome.appended[1]
            .content
            .contains("children still running"));
    }

    #[tokio::test]
    async fn accepts_generated_image_when_provider_finishes_without_text() {
        let provider = MockProvider::new(vec![
            vec![ChatDelta::ToolCall(ToolCallRequest {
                id: "image-call".into(),
                name: "generate_image".into(),
                arguments: serde_json::json!({ "prompt": "miniQ" }),
            })],
            vec![ChatDelta::Finished],
        ]);
        let (events, _receiver) = tokio::sync::mpsc::channel(16);

        let outcome = run_turn(
            &provider,
            &ImageExecutor,
            Vec::new(),
            events,
            CancellationToken::new(),
        )
        .await
        .unwrap();

        assert!(outcome.final_text.is_empty());
        assert!(has_delivered_media(&outcome.appended));
    }

    #[test]
    fn rejects_image_results_without_a_delivered_path() {
        let mut call = ChatMessage::assistant("");
        call.tool_calls.push(ToolCallRequest {
            id: "image-call".into(),
            name: "generate_image".into(),
            arguments: serde_json::json!({ "prompt": "miniQ" }),
        });

        for result in [
            serde_json::json!({ "error": "generation failed" }),
            serde_json::json!({ "path": "  " }),
        ] {
            assert!(!has_delivered_media(&[
                call.clone(),
                ChatMessage::tool_result("image-call", result.to_string()),
            ]));
        }
    }

    struct FallibleProvider {
        turns: Mutex<std::vec::IntoIter<Vec<Result<ChatDelta, miniq_models::ProviderError>>>>,
        requests: Mutex<Vec<CompletionRequest>>,
    }

    impl FallibleProvider {
        fn new(turns: Vec<Vec<Result<ChatDelta, miniq_models::ProviderError>>>) -> Self {
            Self {
                turns: Mutex::new(turns.into_iter()),
                requests: Mutex::new(Vec::new()),
            }
        }
    }

    #[async_trait]
    impl ModelProvider for FallibleProvider {
        async fn stream_complete(
            &self,
            request: CompletionRequest,
        ) -> Result<miniq_models::DeltaStream, miniq_models::ProviderError> {
            self.requests.lock().unwrap().push(request);
            let turn = self.turns.lock().unwrap().next().ok_or_else(|| {
                miniq_models::ProviderError::Config("no scripted turn".to_string())
            })?;
            Ok(Box::pin(stream::iter(turn)))
        }

        fn describe(&self) -> String {
            "fallible-test-provider".to_string()
        }
    }

    #[tokio::test]
    async fn reports_model_request_and_response_phases() {
        let provider = MockProvider::new(vec![vec![ChatDelta::Text("完成".to_string())]]);
        let (events, mut receiver) = tokio::sync::mpsc::channel(8);

        run_turn(
            &provider,
            &TestExecutor,
            Vec::new(),
            events,
            CancellationToken::new(),
        )
        .await
        .unwrap();

        assert!(matches!(
            receiver.try_recv().unwrap(),
            AgentEvent::ModelRequestStarted {
                step: 1,
                retry: None
            }
        ));
        assert!(matches!(
            receiver.try_recv().unwrap(),
            AgentEvent::ModelResponseStarted {
                step: 1,
                retry: None
            }
        ));
        assert!(matches!(
            receiver.try_recv().unwrap(),
            AgentEvent::TextDelta(delta) if delta == "完成"
        ));
    }

    #[tokio::test]
    async fn hides_gemini_placeholder_before_tool_calls_but_keeps_final_ellipsis() {
        let provider = MockProvider::new(vec![
            vec![
                ChatDelta::Text(".".into()),
                ChatDelta::Text("..".into()),
                ChatDelta::ToolCall(ToolCallRequest {
                    id: "call-0".into(),
                    name: "continue_work".into(),
                    arguments: serde_json::json!({}),
                }),
            ],
            vec![ChatDelta::Text("...".into())],
            vec![ChatDelta::Text("完成".into())],
        ]);
        let (events, mut receiver) = tokio::sync::mpsc::channel(16);
        run_turn(
            &provider,
            &TestExecutor,
            Vec::new(),
            events,
            CancellationToken::new(),
        )
        .await
        .unwrap();
        let mut displayed = String::new();
        while let Ok(event) = receiver.try_recv() {
            match event {
                AgentEvent::TextDelta(text) => displayed.push_str(&text),
                AgentEvent::TextReplaced(text) => displayed = text,
                _ => {}
            }
        }
        assert_eq!(displayed, "完成");

        let provider = MockProvider::new(vec![vec![ChatDelta::Text("...".into())]]);
        let (events, mut receiver) = tokio::sync::mpsc::channel(8);
        let outcome = run_turn(
            &provider,
            &TestExecutor,
            Vec::new(),
            events,
            CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(outcome.final_text, "...");
        assert!(matches!(
            receiver.try_recv().unwrap(),
            AgentEvent::ModelRequestStarted { .. }
        ));
        while let Ok(event) = receiver.try_recv() {
            if let AgentEvent::TextDelta(text) = event {
                assert_eq!(text, "...");
                return;
            }
        }
        panic!("final ellipsis was not streamed");
    }

    #[tokio::test]
    async fn separates_text_from_sequential_model_steps_without_splitting_chunks() {
        let mut inspect = vec![
            ChatDelta::Text("检查".to_string()),
            ChatDelta::Text("文件".to_string()),
        ];
        inspect.extend(tool_turn(0));
        let mut analyze = vec![ChatDelta::Text("分析完成\n".to_string())];
        analyze.extend(tool_turn(1));
        let mut edit = vec![ChatDelta::Text("修改完成\n\n".to_string())];
        edit.extend(tool_turn(2));
        let provider = MockProvider::new(vec![
            inspect,
            analyze,
            edit,
            vec![ChatDelta::Text("全部完成".to_string())],
        ]);
        let (events, mut receiver) = tokio::sync::mpsc::channel(16);

        run_turn(
            &provider,
            &TestExecutor,
            Vec::new(),
            events,
            CancellationToken::new(),
        )
        .await
        .unwrap();

        let mut deltas = Vec::new();
        let mut segments = Vec::new();
        let mut current = String::new();
        while let Ok(event) = receiver.try_recv() {
            match event {
                AgentEvent::TextDelta(delta) => {
                    current.push_str(&delta);
                    deltas.push(delta);
                }
                AgentEvent::TextCommitted => segments.push(std::mem::take(&mut current)),
                _ => {}
            }
        }
        segments.push(current);
        assert_eq!(
            segments,
            ["检查文件", "分析完成\n", "修改完成\n\n", "全部完成"]
        );
        assert_eq!(
            deltas,
            ["检查", "文件", "分析完成\n", "修改完成\n\n", "全部完成"]
        );
    }

    /// Mimics `tool_search`: executing the search unlocks another tool, which
    /// must be advertised on the very next model request of the same turn.
    struct UnlockingExecutor {
        unlocked: std::sync::atomic::AtomicBool,
        steps: Mutex<Vec<usize>>,
    }

    #[async_trait]
    impl ToolExecutor for UnlockingExecutor {
        fn specs(&self) -> Vec<ToolSpec> {
            let mut specs = vec![ToolSpec {
                name: "tool_search".to_string(),
                description: "search".to_string(),
                parameters: serde_json::json!({ "type": "object" }),
            }];
            if self.unlocked.load(Ordering::SeqCst) {
                specs.push(ToolSpec {
                    name: "unlocked_tool".to_string(),
                    description: "unlocked".to_string(),
                    parameters: serde_json::json!({ "type": "object" }),
                });
            }
            specs
        }

        fn specs_for(&self, ctx: &TurnToolCtx) -> Vec<ToolSpec> {
            self.steps.lock().unwrap().push(ctx.step);
            self.specs()
        }

        async fn execute(&self, _call: &ToolCallRequest) -> Result<Value, AgentError> {
            self.unlocked.store(true, Ordering::SeqCst);
            Ok(serde_json::json!({ "tools": [{"name": "unlocked_tool"}] }))
        }
    }

    #[tokio::test]
    async fn tools_unlocked_mid_turn_are_visible_on_the_next_request() {
        let provider = MockProvider::new(vec![
            vec![ChatDelta::ToolCall(ToolCallRequest {
                id: "call-0".into(),
                name: "tool_search".into(),
                arguments: serde_json::json!({"query": "select:unlocked_tool"}),
            })],
            vec![ChatDelta::Text("done".into())],
        ]);
        let executor = UnlockingExecutor {
            unlocked: Default::default(),
            steps: Mutex::new(Vec::new()),
        };
        let (events, _receiver) = tokio::sync::mpsc::channel(32);
        run_turn(
            &provider,
            &executor,
            vec![ChatMessage::user("find")],
            events,
            CancellationToken::new(),
        )
        .await
        .unwrap();

        let requests = provider.requests.lock().unwrap();
        let names = |index: usize| {
            requests[index]
                .tools
                .iter()
                .map(|tool| tool.name.clone())
                .collect::<Vec<_>>()
        };
        assert!(!names(0).contains(&"unlocked_tool".to_string()));
        assert!(names(1).contains(&"unlocked_tool".to_string()));
        let steps = executor.steps.lock().unwrap();
        assert!(steps.contains(&1) && steps.contains(&2));
    }

    #[tokio::test]
    async fn preserves_provider_context_across_tool_steps_and_final_history() {
        let tool_context = miniq_models::ProviderContext {
            protocol: miniq_models::ApiProtocol::AnthropicMessages,
            data: serde_json::json!([
                {"type":"thinking","thinking":"private","signature":"signed"},
                {"type":"tool_use","id":"call-0","name":"continue_work","input":{"index":0}}
            ]),
        };
        let final_context = miniq_models::ProviderContext {
            protocol: miniq_models::ApiProtocol::AnthropicMessages,
            data: serde_json::json!([{"type":"text","text":"done"}]),
        };
        let provider = MockProvider::new(vec![
            vec![
                ChatDelta::Context(tool_context.clone()),
                ChatDelta::ToolCall(ToolCallRequest {
                    id: "call-0".into(),
                    name: "continue_work".into(),
                    arguments: serde_json::json!({"index": 0}),
                }),
            ],
            vec![
                ChatDelta::Text("done".into()),
                ChatDelta::Context(final_context.clone()),
            ],
        ]);
        let (events, _receiver) = tokio::sync::mpsc::channel(8);

        let outcome = run_turn(
            &provider,
            &TestExecutor,
            vec![ChatMessage::user("work")],
            events,
            CancellationToken::new(),
        )
        .await
        .unwrap();

        assert_eq!(
            outcome.appended[0].provider_context,
            Some(tool_context.clone())
        );
        assert_eq!(
            provider.requests.lock().unwrap()[1]
                .messages
                .iter()
                .find(|message| !message.tool_calls.is_empty())
                .unwrap()
                .provider_context,
            Some(tool_context)
        );
        assert_eq!(
            outcome.provider_history.last().unwrap().provider_context,
            Some(final_context)
        );
    }

    #[tokio::test]
    async fn continues_until_final_answer_after_more_than_96_tool_rounds() {
        let mut turns = (0..128).map(tool_turn).collect::<Vec<_>>();
        turns.push(vec![ChatDelta::Text("finished".to_string())]);
        let provider = MockProvider::new(turns);
        let (events, mut receiver) = tokio::sync::mpsc::channel(300);

        let outcome = run_turn(
            &provider,
            &TestExecutor,
            Vec::new(),
            events,
            CancellationToken::new(),
        )
        .await
        .expect("the turn should continue past the previous limit");

        assert_eq!(outcome.final_text, "finished");
        assert_eq!(outcome.appended.len(), 256);
        assert_eq!(provider.requests.lock().unwrap().len(), 129);
        let mut request_steps = Vec::new();
        while let Ok(event) = receiver.try_recv() {
            if let AgentEvent::ModelRequestStarted { step, .. } = event {
                request_steps.push(step);
            }
        }
        assert_eq!(request_steps, (1..=129).collect::<Vec<_>>());
    }

    #[tokio::test]
    async fn retries_an_empty_completion_instead_of_saving_it() {
        let provider = MockProvider::new(vec![Vec::new(), vec![ChatDelta::Text("done".into())]]);
        let (events, _receiver) = tokio::sync::mpsc::channel(16);

        let outcome = run_turn(
            &provider,
            &TestExecutor,
            vec![ChatMessage::user("work")],
            events,
            CancellationToken::new(),
        )
        .await
        .unwrap();

        assert_eq!(outcome.final_text, "done");
        let requests = provider.requests.lock().unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].max_output_tokens, None);
        assert_eq!(requests[1].max_output_tokens, None);
    }

    #[tokio::test]
    async fn retries_a_truncated_response_with_provider_defaults() {
        let provider = FallibleProvider::new(vec![
            vec![Err(miniq_models::ProviderError::OutputLimitReached(
                miniq_models::OutputTokenUsage::default(),
            ))],
            vec![
                Ok(ChatDelta::Text("complete".into())),
                Ok(ChatDelta::Finished),
            ],
        ]);
        let (events, _receiver) = tokio::sync::mpsc::channel(16);

        let outcome = run_turn(
            &provider,
            &TestExecutor,
            vec![ChatMessage::user("work")],
            events,
            CancellationToken::new(),
        )
        .await
        .unwrap();

        assert_eq!(outcome.final_text, "complete");
        let requests = provider.requests.lock().unwrap();
        assert_eq!(requests[0].max_output_tokens, None);
        assert_eq!(requests[1].max_output_tokens, None);
    }

    #[tokio::test]
    async fn does_not_send_the_advertised_output_cap() {
        let provider = MockProvider::new(vec![vec![ChatDelta::Text("done".into())]])
            .with_capabilities(ModelCapabilities {
                preferred_api_protocol: None,
                supported_api_protocols: None,
                max_output_tokens: Some(4_096),
                max_context_tokens: Some(32_000),
                reasoning_efforts: None,
            });
        let (events, _receiver) = tokio::sync::mpsc::channel(8);

        run_turn(
            &provider,
            &TestExecutor,
            vec![ChatMessage::user("work")],
            events,
            CancellationToken::new(),
        )
        .await
        .unwrap();

        let requests = provider.requests.lock().unwrap();
        assert_eq!(requests[0].max_output_tokens, None);
        let expected_threshold = 28_800usize.saturating_sub(response_language::token_overhead(
            &[ChatMessage::user("work")],
            miniq_models::ModelCallPurpose::Task,
        ));
        assert_eq!(
            requests[0].context_compact_threshold,
            Some(expected_threshold as u32)
        );
    }

    #[test]
    fn default_context_budget_tracks_provider_capacity_and_preserves_explicit_limits() {
        let capabilities = ModelCapabilities {
            max_context_tokens: Some(1_000_000),
            max_output_tokens: Some(128_000),
            ..Default::default()
        };
        assert_eq!(
            effective_context_policy(&ContextPolicy::default(), &capabilities).soft_limit_tokens,
            900_000
        );
        let configured = ContextPolicy {
            auto_limit: false,
            soft_limit_tokens: 128_000,
            ..Default::default()
        };
        assert_eq!(
            effective_context_policy(&configured, &capabilities).soft_limit_tokens,
            128_000
        );
        let explicit_default = ContextPolicy {
            auto_limit: false,
            ..Default::default()
        };
        assert_eq!(
            effective_context_policy(&explicit_default, &capabilities).soft_limit_tokens,
            64_000
        );
        assert_eq!(
            effective_context_policy(&ContextPolicy::default(), &ModelCapabilities::default())
                .soft_limit_tokens,
            64_000
        );
    }

    #[tokio::test]
    async fn compacts_before_retrying_a_context_overflow() {
        let provider = FallibleProvider::new(vec![
            vec![Err(ProviderError::ContextWindowExceeded)],
            vec![
                Ok(ChatDelta::Text("working summary".into())),
                Ok(ChatDelta::Finished),
            ],
            vec![Ok(ChatDelta::Text("done".into()))],
        ]);
        let history = vec![
            ChatMessage::system("system"),
            ChatMessage::user("x".repeat(3_000)),
            ChatMessage::assistant("y".repeat(3_000)),
            ChatMessage::user("continue"),
        ];
        let (events, _receiver) = tokio::sync::mpsc::channel(16);

        let outcome = run_turn(
            &provider,
            &TestExecutor,
            history,
            events,
            CancellationToken::new(),
        )
        .await
        .unwrap();

        assert_eq!(outcome.final_text, "done");
        let requests = provider.requests.lock().unwrap();
        assert_eq!(requests.len(), 3);
        assert!(!requests[0].tools.is_empty());
        assert!(requests[1].tools.is_empty());
        assert!(!requests[2].tools.is_empty());
        assert!(
            estimate_request_tokens(&requests[2].messages, &requests[2].tools)
                < estimate_request_tokens(&requests[0].messages, &requests[0].tools)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn returns_a_clear_error_when_empty_retries_are_exhausted() {
        let provider = MockProvider::new(vec![Vec::new(); 11]);
        let (events, _receiver) = tokio::sync::mpsc::channel(64);

        let error = run_turn(
            &provider,
            &TestExecutor,
            vec![ChatMessage::user("work")],
            events,
            CancellationToken::new(),
        )
        .await
        .unwrap_err();

        assert!(
            matches!(&error, AgentError::ModelRetryStopped { attempts: 10, max_attempts: 10, last_error, .. } if last_error == &ProviderError::EmptyResponse.to_string())
        );
        assert!(error.to_string().contains("已达到重试次数上限"));
    }

    struct LargeResultExecutor;

    #[async_trait]
    impl ToolExecutor for LargeResultExecutor {
        fn specs(&self) -> Vec<ToolSpec> {
            TestExecutor.specs()
        }

        async fn execute(&self, _call: &ToolCallRequest) -> Result<Value, AgentError> {
            Ok(serde_json::json!({"content": "x".repeat(4_000)}))
        }
    }

    #[tokio::test]
    async fn compacts_large_tool_results_during_the_same_turn() {
        let provider = MockProvider::new(vec![
            tool_turn(0),
            vec![ChatDelta::Text("finished".to_string())],
        ]);
        let (events, mut receiver) = tokio::sync::mpsc::channel(32);
        let history = vec![ChatMessage::user("work")];
        let request_budget = estimate_request_tokens(
            &response_language::request_messages(&history, miniq_models::ModelCallPurpose::Task),
            &tool_history::ToolHistoryExecutor::new(&LargeResultExecutor, true).specs(),
        ) + 300;
        let limits = RunLimits {
            context_policy: ContextPolicy {
                auto_limit: false,
                soft_limit_tokens: request_budget,
                preserve_recent_messages: 0,
                prune_tool_results_over_tokens: 10,
                summary_batch_tokens: 100,
            },
            ..RunLimits::default()
        };

        let outcome = run_turn_with_limits(
            &provider,
            &LargeResultExecutor,
            history,
            events,
            CancellationToken::new(),
            limits,
        )
        .await
        .unwrap();

        let tool_result = outcome
            .provider_history
            .iter()
            .find(|message| message.role == miniq_models::ChatRole::Tool)
            .unwrap();
        assert!(tool_result.content.contains("oversized_tool_result"));
        assert!(provider.requests.lock().unwrap().iter().all(|request| {
            estimate_request_tokens(&request.messages, &request.tools) <= request_budget
        }));
        let mut saw_compaction = false;
        while let Ok(event) = receiver.try_recv() {
            saw_compaction |= matches!(event, AgentEvent::ContextCompacted { .. });
        }
        assert!(saw_compaction);
    }

    #[tokio::test]
    async fn cancellation_still_stops_the_unbounded_loop() {
        let provider = MockProvider::new(vec![tool_turn(0)]);
        let cancel = CancellationToken::new();
        cancel.cancel();
        let (events, _receiver) = tokio::sync::mpsc::channel(1);

        let error = match run_turn(&provider, &TestExecutor, Vec::new(), events, cancel).await {
            Ok(_) => panic!("a cancelled turn must stop"),
            Err(error) => error,
        };

        assert!(matches!(error, AgentError::Cancelled));
    }

    #[tokio::test]
    async fn stops_a_repeated_identical_tool_loop() {
        let repeated = vec![ChatDelta::ToolCall(ToolCallRequest {
            id: "call".to_string(),
            name: "continue_work".to_string(),
            arguments: serde_json::json!({"same": true}),
        })];
        let provider = MockProvider::new(vec![
            repeated.clone(),
            repeated.clone(),
            repeated.clone(),
            repeated.clone(),
            repeated,
        ]);
        let (events, _receiver) = tokio::sync::mpsc::channel(64);

        let error = run_turn_with_limits(
            &provider,
            &TestExecutor,
            Vec::new(),
            events,
            CancellationToken::new(),
            RunLimits {
                max_steps: Some(20),
                repeated_tool_batch_limit: 4,
                ..RunLimits::default()
            },
        )
        .await
        .unwrap_err();

        assert!(matches!(
            error,
            AgentError::RepeatedToolLoop { repetitions: 4 }
        ));
    }

    struct ParallelExecutor {
        active: Arc<AtomicUsize>,
        peak: Arc<AtomicUsize>,
    }

    #[async_trait]
    impl ToolExecutor for ParallelExecutor {
        fn specs(&self) -> Vec<ToolSpec> {
            Vec::new()
        }

        fn execution_mode(&self, _call: &ToolCallRequest) -> ToolExecutionMode {
            ToolExecutionMode::Parallel
        }

        async fn execute(&self, _call: &ToolCallRequest) -> Result<Value, AgentError> {
            let active = self.active.fetch_add(1, Ordering::SeqCst) + 1;
            self.peak.fetch_max(active, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_millis(20)).await;
            self.active.fetch_sub(1, Ordering::SeqCst);
            Ok(serde_json::json!({"ok": true}))
        }
    }

    #[tokio::test]
    async fn executes_a_parallel_safe_tool_batch_concurrently() {
        let calls = (0..3)
            .map(|index| {
                ChatDelta::ToolCall(ToolCallRequest {
                    id: format!("call-{index}"),
                    name: "read".to_string(),
                    arguments: serde_json::json!({"index": index}),
                })
            })
            .collect();
        let provider = MockProvider::new(vec![calls, vec![ChatDelta::Text("done".into())]]);
        let active = Arc::new(AtomicUsize::new(0));
        let peak = Arc::new(AtomicUsize::new(0));
        let executor = ParallelExecutor {
            active,
            peak: peak.clone(),
        };
        let (events, _receiver) = tokio::sync::mpsc::channel(8);

        let outcome = run_turn(
            &provider,
            &executor,
            Vec::new(),
            events,
            CancellationToken::new(),
        )
        .await
        .unwrap();

        assert_eq!(outcome.final_text, "done");
        assert_eq!(peak.load(Ordering::SeqCst), 3);
    }
}
