//! SessionToolExecutor: bridges the agent runtime to the ToolRouter with
//! risk gating, approval, persistence and audit.
//!
//! Flow per call: evaluate risk -> (blocked? reject) -> (medium/high?
//! approval) -> execute -> persist + events + audit. Every path returns a
//! structured JSON result so the model can react.

use async_trait::async_trait;
use miniq_agent::{AgentError, ToolExecutionMode, ToolExecutor};
use miniq_models::{ProviderConfig, ToolCallRequest, ToolSpec};
use miniq_protocol::{ApprovalStatus, Event, RiskLevel, SessionStatus, ToolCallStatus};
use miniq_tools::{ToolContext, ToolRouter};
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use crate::state::{AppState, ApprovalDecision};

mod adaptation;
pub(crate) mod approval;
mod background_gate;
pub(crate) mod checkpoint;
mod effective_set;
mod execution;
mod hooks;
mod image_history;
mod interaction;
#[cfg(test)]
mod permission_tests;
mod plan;
mod plan_review;

use adaptation::unknown_tool_output;

/// Tool specs a real request for this session would send.
///
/// Context accounting calls this instead of `router.specs()` so a usage
/// estimate counts the effective set: plugin and MCP filtering apply exactly
/// as they do when the agent builds a completion request.
pub(crate) fn session_tool_specs(
    state: &AppState,
    config: Option<&ProviderConfig>,
) -> Vec<ToolSpec> {
    let media = config.map(|config| state.media_config_for(config));
    effective_set::effective_set(state, &state.router, media.as_ref()).specs
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum PermissionPolicy {
    #[default]
    Inherit,
    AcceptEdits,
    DontAsk,
}

#[cfg(test)]
use interaction::{unattended_default, wait_for_question_answer};

pub struct SessionToolExecutor {
    pub state: AppState,
    pub session_id: String,
    pub router: std::sync::Arc<ToolRouter>,
    pub ctx: ToolContext,
    pub cancel: CancellationToken,
    pub(crate) permission_policy: PermissionPolicy,
    pub(crate) review_plan: std::sync::Mutex<Option<plan_review::ReviewPlan>>,
}

impl SessionToolExecutor {
    fn tool_result_status(call: &ToolCallRequest, output: &Value) -> ToolCallStatus {
        let shell_tool = matches!(
            call.name.as_str(),
            "shell_run" | "shell_batch" | "process_output" | "process_input"
        );
        if shell_tool && output.get("ok") == Some(&Value::Bool(false)) {
            ToolCallStatus::Failed
        } else {
            ToolCallStatus::Succeeded
        }
    }

    pub(crate) fn owner_agent_id(&self) -> Option<&str> {
        self.ctx
            .agents
            .as_ref()
            .and_then(|bridge| bridge.owner_agent_id())
    }
    fn resolve_registered_call(&self, call: &ToolCallRequest) -> Option<ToolCallRequest> {
        let name = self.router.resolve_registered_name(&call.name)?;
        (name != call.name).then(|| ToolCallRequest {
            id: call.id.clone(),
            name,
            arguments: call.arguments.clone(),
        })
    }

    pub(crate) fn audit(&self, event_type: &str, payload: Value) {
        if let Err(e) =
            self.state
                .store
                .append_audit_event(Some(&self.session_id), event_type, &payload)
        {
            tracing::error!("audit write failed: {e}");
        }
    }

    /// Pattern used for "approve for session": tool name, refined so a broad
    /// grant is impossible — shell commands are scoped to the program token
    /// (approving `cargo ...` does not unlock `rm`), network tools to the
    /// target domain (approving example.com does not unlock other hosts).
    /// Identity an "always allow" rule is bound to (plan v3 §4.3). Built-in
    /// tools bind to the approval pattern so e.g. `shell_run:git` never covers
    /// every shell command; plugin tools bind per tool and plugin version.
    fn approval_binding(
        &self,
        call: &ToolCallRequest,
        approval_pattern: &str,
    ) -> crate::approval_rules::ApprovalBinding {
        use crate::approval_rules::{desc_hash, major_version, ApprovalBinding};
        let hash = self
            .router
            .get(&call.name)
            .map(|tool| desc_hash(tool.description(), &tool.parameters_schema()))
            .unwrap_or_default();
        match self.router.origin(&call.name) {
            Some(miniq_tools::ToolOrigin::Plugin {
                id,
                runtime,
                version,
            }) => ApprovalBinding {
                origin: format!("plugin:{id}/{}", call.name),
                source_id: format!("local:{id}"),
                signer: None,
                transport_fingerprint: runtime,
                desc_hash: hash,
                plugin_major: major_version(&version),
            },
            _ => ApprovalBinding {
                origin: format!("builtin:{approval_pattern}"),
                source_id: "builtin".into(),
                signer: None,
                transport_fingerprint: "builtin".into(),
                desc_hash: hash,
                plugin_major: None,
            },
        }
    }

    fn approval_pattern(&self, call: &ToolCallRequest) -> String {
        if let Some(scope) = self
            .router
            .get(&call.name)
            .and_then(|tool| tool.approval_scope(&self.ctx, &call.arguments))
        {
            return format!("{}:{scope}", call.name);
        }
        match call.name.as_str() {
            "shell_run" => {
                let program = call
                    .arguments
                    .get("command")
                    .and_then(|c| c.as_str())
                    .and_then(|c| c.split_whitespace().next())
                    .unwrap_or("");
                format!("shell_run:{program}")
            }
            "web_fetch" | "http_request" => {
                let host = miniq_tools::url_host(&call.arguments).unwrap_or_default();
                format!("{}:{host}", call.name)
            }
            "browser_automation" => {
                // No observed origin: approval is for this call only.
                format!("browser_automation:call:{}", call.id)
            }
            "app_automation" => {
                // Only the tool can establish a valid app/window scope. An
                // absent scope must never grant access to every application.
                format!("app_automation:call:{}", call.id)
            }
            "mcp_call" => {
                let server = call
                    .arguments
                    .get("server")
                    .and_then(|s| s.as_str())
                    .unwrap_or("");
                format!("mcp_call:{server}")
            }
            "computer_use" => format!(
                "computer_use:{}",
                call.arguments
                    .get("action")
                    .and_then(Value::as_str)
                    .unwrap_or("unknown")
            ),
            _ => call.name.clone(),
        }
    }

    /// Ask the user. Returns Ok(true) to proceed, Ok(false) if rejected.
    async fn request_approval(
        &self,
        call: &ToolCallRequest,
        tool_call_id: &str,
        risk: &miniq_sandbox::Risk,
        approval_pattern: &str,
        binding: &crate::approval_rules::ApprovalBinding,
    ) -> Result<bool, AgentError> {
        let approval_reason =
            if approval::restricted_document_statistics_operation(&call.name, &call.arguments) {
                "document_statistics".to_string()
            } else if call.name == "shell_run" {
                if risk.reason.contains("network") {
                    "network_access".to_string()
                } else if risk.reason.contains("destructive") {
                    "filesystem_write".to_string()
                } else if risk.reason.contains("interactive") {
                    "interactive_process".to_string()
                } else {
                    "shell_command".to_string()
                }
            } else {
                risk.reason.clone()
            };
        let approval = self
            .state
            .store
            .create_approval(&self.session_id, tool_call_id, risk.level, &approval_reason)
            .map_err(|e| {
                AgentError::Provider(miniq_models::ProviderError::Config(e.to_string()))
            })?;
        let rx = self.state.register_approval(&approval.id);

        let _ = self
            .state
            .store
            .update_session_status(&self.session_id, SessionStatus::WaitingApproval);
        self.state.emit(Event::SessionStatusChanged {
            session_id: self.session_id.clone(),
            status: SessionStatus::WaitingApproval,
        });
        self.state.emit(Event::ApprovalRequested {
            session_id: self.session_id.clone(),
            approval: approval.clone(),
            tool_name: call.name.clone(),
            input: crate::security::redacted(call.arguments.clone()),
            risk_level: risk.level,
        });
        self.audit(
            "approval_requested",
            json!({"approvalId": approval.id, "tool": call.name, "risk": risk.level.as_str()}),
        );

        let decision = tokio::select! {
            _ = self.cancel.cancelled() => {
                // Turn cancelled while waiting: clean up the pending entry.
                self.state.pending_approvals.lock().unwrap().remove(&approval.id);
                let _ = self.state.store.resolve_approval(&approval.id, ApprovalStatus::Rejected);
                return Err(AgentError::Cancelled);
            }
            decision = rx => decision.unwrap_or(ApprovalDecision::Reject),
        };

        let (status, proceed) = match decision {
            ApprovalDecision::Approve => (ApprovalStatus::Approved, true),
            ApprovalDecision::ApproveForSession => {
                self.state
                    .allow_for_session(&self.session_id, approval_pattern);
                (ApprovalStatus::ApprovedForSession, true)
            }
            ApprovalDecision::AlwaysAllowTool => {
                let rule = self
                    .state
                    .approval_rules
                    .allow(&call.name, binding.clone(), "local");
                self.audit(
                    "approval_rule_created",
                    json!({"ruleId": rule.id, "tool": call.name, "origin": rule.binding.origin}),
                );
                (ApprovalStatus::ApprovedAlways, true)
            }
            ApprovalDecision::Reject => (ApprovalStatus::Rejected, false),
        };

        let resolved = self
            .state
            .store
            .resolve_approval(&approval.id, status)
            .unwrap_or(approval);
        self.state.emit(Event::ApprovalResolved {
            session_id: self.session_id.clone(),
            approval: resolved,
        });
        self.audit(
            "approval_resolved",
            json!({"tool": call.name, "status": status.as_str()}),
        );

        // Back to running for the rest of the turn.
        let _ = self
            .state
            .store
            .update_session_status(&self.session_id, SessionStatus::Running);
        self.state.emit(Event::SessionStatusChanged {
            session_id: self.session_id.clone(),
            status: SessionStatus::Running,
        });
        Ok(proceed)
    }

    async fn run_tool_call(
        &self,
        call: &ToolCallRequest,
        tool_call_id: &str,
        created_at: &str,
        approved_readable_file: Option<std::path::PathBuf>,
    ) -> Result<Value, AgentError> {
        let _ = self
            .state
            .store
            .update_tool_call_status(tool_call_id, ToolCallStatus::Running);
        self.state.emit(Event::ToolCallStarted {
            session_id: self.session_id.clone(),
            agent_id: self.owner_agent_id().map(str::to_owned),
            tool_call_id: tool_call_id.to_string(),
            tool_name: call.name.clone(),
            input: crate::security::redacted(call.arguments.clone()),
            created_at: Some(created_at.into()),
        });

        // User preToolUse hooks may veto the call (exit 2).
        if let Some(reason) = self.pre_tool_use_hooks(call).await {
            let output = json!({"error": format!("Blocked by preToolUse hook: {reason}")});
            self.finish(tool_call_id, ToolCallStatus::Failed, &output);
            return Ok(output);
        }

        // ask_user is interactive: handled here, not by the router.
        if call.name == "ask_user" {
            if let Err(error) = miniq_tools::validate_ask_user_input(&call.arguments) {
                let output = json!({"error": error.to_string()});
                self.finish(tool_call_id, ToolCallStatus::Failed, &output);
                return Ok(output);
            }
            let result = self.ask_user(call, tool_call_id).await;
            return match result {
                Ok(output) => {
                    self.finish(tool_call_id, ToolCallStatus::Succeeded, &output);
                    Ok(output)
                }
                Err(e) => {
                    let output = json!({"cancelled": true});
                    self.finish(tool_call_id, ToolCallStatus::Cancelled, &output);
                    Err(e)
                }
            };
        }

        // Back up the target before any file-mutating tool runs.
        let checkpoints = self.take_checkpoints(call, tool_call_id);

        let mut ctx = self.ctx.clone().with_cancellation(self.cancel.clone());
        if let Some(file) = approved_readable_file {
            ctx = ctx.with_readable_file(file);
        }
        let result = tokio::select! {
            _ = self.cancel.cancelled() => {
                self.record_checkpoint_results(&checkpoints);
                let output = json!({"cancelled": true});
                self.finish(tool_call_id, ToolCallStatus::Cancelled, &output);
                return Err(AgentError::Cancelled);
            }
            result = self.router.dispatch(&ctx, &call.name, call.arguments.clone()) => result,
        };
        self.record_checkpoint_results(&checkpoints);
        let checkpoint_ids = checkpoints
            .iter()
            .map(|checkpoint| checkpoint.id.as_str())
            .collect::<Vec<_>>();

        match result {
            Ok(mut output) => {
                if let Some(id) = checkpoint_ids.first() {
                    output["checkpointId"] = json!(id);
                }
                if checkpoint_ids.len() > 1 {
                    output["checkpointIds"] = json!(checkpoint_ids);
                }
                hooks::after_success(self, call, &output);
                self.post_tool_use_hooks(call, &mut output).await;
                self.finish(
                    tool_call_id,
                    Self::tool_result_status(call, &output),
                    &output,
                );
                Ok(output)
            }
            Err(e) => {
                // Tool errors are surfaced to the model, not fatal to the turn.
                let mut output = json!({"error": e.to_string()});
                self.post_tool_use_hooks(call, &mut output).await;
                self.finish(tool_call_id, ToolCallStatus::Failed, &output);
                Ok(output)
            }
        }
    }

    fn user_hook_context(&self) -> crate::hooks::HookContext {
        let workspace_id = self.ctx.workspace_id.clone().unwrap_or_else(|| {
            self.state
                .store
                .get_session(&self.session_id)
                .map(|session| session.workspace_id)
                .unwrap_or_default()
        });
        crate::hooks::HookContext {
            session_id: self.session_id.clone(),
            workspace_id,
            cwd: self.ctx.workspace.clone(),
        }
    }

    /// Run user `preToolUse` hooks; `Some(reason)` means the call is blocked.
    async fn pre_tool_use_hooks(&self, call: &ToolCallRequest) -> Option<String> {
        use crate::hooks::{configured, run_event, HookEvent, HookPayload};
        if configured(&self.state, HookEvent::PreToolUse, Some(&call.name)).is_empty() {
            return None;
        }
        let payload = HookPayload {
            tool_name: Some(call.name.clone()),
            tool_input: Some(crate::security::redacted(call.arguments.clone())),
            ..Default::default()
        };
        let context = self.user_hook_context();
        run_event(&self.state, &context, HookEvent::PreToolUse, payload)
            .await
            .blocked
    }

    /// Run user `postToolUse` hooks; exit-2 stderr is appended as feedback.
    async fn post_tool_use_hooks(&self, call: &ToolCallRequest, output: &mut Value) {
        use crate::hooks::{configured, run_event, HookEvent, HookPayload};
        if configured(&self.state, HookEvent::PostToolUse, Some(&call.name)).is_empty() {
            return;
        }
        let payload = HookPayload {
            tool_name: Some(call.name.clone()),
            tool_input: Some(crate::security::redacted(call.arguments.clone())),
            tool_output: Some(crate::security::redacted(output.clone())),
            ..Default::default()
        };
        let context = self.user_hook_context();
        let outcome = run_event(&self.state, &context, HookEvent::PostToolUse, payload).await;
        if outcome.feedback.is_empty() {
            return;
        }
        let feedback = format!("postToolUse hook feedback: {}", outcome.feedback.join("\n"));
        if !output.is_object() {
            *output = json!({ "result": output.take() });
        }
        output["hookFeedback"] = json!(feedback);
    }

    fn finish(&self, tool_call_id: &str, status: ToolCallStatus, output: &Value) {
        let mut redacted_output = crate::security::redacted(output.clone());
        // Keep the display copy bounded for both the database and the UI event.
        miniq_memory::cap_stored_output(&mut redacted_output);
        let completed_at =
            match self
                .state
                .store
                .finish_tool_call(tool_call_id, status, Some(&redacted_output))
            {
                Ok(completed_at) => Some(completed_at),
                Err(error) => {
                    tracing::error!(%error, "tool call persist failed");
                    None
                }
            };
        self.state.emit(Event::ToolCallFinished {
            session_id: self.session_id.clone(),
            tool_call_id: tool_call_id.to_string(),
            status,
            output: Some(redacted_output),
            completed_at,
        });
    }
}

#[async_trait]
impl ToolExecutor for SessionToolExecutor {
    fn completion_review(&self) -> Option<miniq_agent::CompletionReview<'_>> {
        self.plan_completion_review()
    }

    fn should_verify_completion(&self) -> bool {
        let has_review_plan = self
            .review_plan
            .lock()
            .expect("plan review mutex poisoned")
            .is_some();
        has_review_plan
            && self
                .state
                .store
                .session_plan(&self.session_id)
                .map(|plan| {
                    !plan.is_empty()
                        && plan
                            .iter()
                            .any(|task| task.status != miniq_protocol::PlanTaskStatus::Completed)
                })
                .unwrap_or(false)
    }

    fn specs(&self) -> Vec<ToolSpec> {
        self.effective_set().specs
    }

    async fn record_history_read(
        &self,
        call: &ToolCallRequest,
        output: &Value,
    ) -> Result<(), AgentError> {
        self.persist_history_read(call, output)
    }

    fn result_images(
        &self,
        call: &ToolCallRequest,
        output: &Value,
    ) -> Vec<miniq_models::ChatImage> {
        let resolved = self.resolve_registered_call(call);
        let call = resolved.as_ref().unwrap_or(call);
        let adapted = miniq_tools::adapt_native_tool_call(call).ok().flatten();
        let call = adapted
            .as_ref()
            .map(|adapted| &adapted.call)
            .unwrap_or(call);
        let name = &call.name;
        self.router
            .get(name)
            .map(|tool| tool.output_images(&self.ctx, output))
            .unwrap_or_default()
    }

    fn execution_mode(&self, call: &ToolCallRequest) -> ToolExecutionMode {
        let resolved = self.resolve_registered_call(call);
        let call = resolved.as_ref().unwrap_or(call);
        let name = miniq_tools::canonical_native_tool_name(&call.name).unwrap_or(&call.name);
        execution::mode(name, &call.arguments, self.router.origin(name))
    }

    fn call_fingerprint(&self, call: &ToolCallRequest) -> String {
        let resolved = self.resolve_registered_call(call);
        let call = resolved.as_ref().unwrap_or(call);
        let adapted = miniq_tools::adapt_native_tool_call(call).ok().flatten();
        let call = adapted
            .as_ref()
            .map(|adapted| &adapted.call)
            .unwrap_or(call);
        serde_json::to_string(&(&call.name, &call.arguments)).unwrap_or_default()
    }

    async fn completion_gate(&self, cancel: &CancellationToken) -> Option<String> {
        if let Some(instruction) = self
            .background_children_gate(cancel, background_gate::BACKGROUND_SETTLE_TIMEOUT)
            .await
        {
            return Some(instruction);
        }
        // Child agents settle first: their results are evidence the checklist
        // cannot be finished without.
        self.continuation_instruction()
    }

    async fn execute(&self, call: &ToolCallRequest) -> Result<Value, AgentError> {
        let resolved = self.resolve_registered_call(call);
        let call = resolved.as_ref().unwrap_or(call);
        let adapted = match miniq_tools::adapt_native_tool_call(call) {
            Ok(adapted) => adapted,
            Err(error) => {
                let output = json!({
                    "error": {
                        "code": error.code,
                        "message": error.message,
                        "requestedTool": error.requested_tool,
                    }
                });
                let tool_call = self
                    .state
                    .store
                    .create_tool_call(
                        &self.session_id,
                        &call.name,
                        &crate::security::redacted(call.arguments.clone()),
                        self.owner_agent_id(),
                        ToolCallStatus::Pending,
                    )
                    .map_err(|e| {
                        AgentError::Provider(miniq_models::ProviderError::Config(e.to_string()))
                    })?;
                self.audit(
                    "native_tool_adaptation_failed",
                    json!({"toolCallId": tool_call.id, "requestedTool": call.name, "code": error.code}),
                );
                self.state.emit(Event::ToolCallStarted {
                    session_id: self.session_id.clone(),
                    agent_id: self.owner_agent_id().map(str::to_owned),
                    tool_call_id: tool_call.id.clone(),
                    tool_name: call.name.clone(),
                    input: crate::security::redacted(call.arguments.clone()),
                    created_at: Some(tool_call.created_at.clone()),
                });
                self.finish(&tool_call.id, ToolCallStatus::Failed, &output);
                return Ok(output);
            }
        };
        let call = adapted
            .as_ref()
            .map(|adapted| &adapted.call)
            .unwrap_or(call);

        // 1. Persist every attempted call, including provider-invented names.
        let tool_call = self
            .state
            .store
            .create_tool_call(
                &self.session_id,
                &call.name,
                &crate::security::redacted(call.arguments.clone()),
                self.owner_agent_id(),
                ToolCallStatus::Pending,
            )
            .map_err(|e| {
                AgentError::Provider(miniq_models::ProviderError::Config(e.to_string()))
            })?;
        if let Some(adapted) = &adapted {
            self.audit(
                "native_tool_adapted",
                json!({
                    "toolCallId": tool_call.id,
                    "requestedTool": adapted.original_name,
                    "tool": call.name,
                    "providerCallId": call.id,
                }),
            );
        }

        // 2. Risk evaluation. Unknown calls are visible in history and give
        // the model the exact current tool list so it can recover next round.
        let mut risk = match self.router.evaluate(&self.ctx, &call.name, &call.arguments) {
            Ok(risk) => risk,
            Err(error) => {
                let output = unknown_tool_output(self.effective_set().names(), call, &error);
                self.audit(
                    "unknown_tool",
                    json!({"toolCallId": tool_call.id, "tool": call.name}),
                );
                self.state.emit(Event::ToolCallStarted {
                    session_id: self.session_id.clone(),
                    agent_id: self.owner_agent_id().map(str::to_owned),
                    tool_call_id: tool_call.id.clone(),
                    tool_name: call.name.clone(),
                    input: crate::security::redacted(call.arguments.clone()),
                    created_at: Some(tool_call.created_at.clone()),
                });
                self.finish(&tool_call.id, ToolCallStatus::Failed, &output);
                return Ok(output);
            }
        };
        // 2b. Effective-set gate: tools outside this turn's effective set
        // (disabled plugin, disabled/unknown MCP server) fail before approval.
        if let Some(output) = self.effective_set_rejection(call) {
            self.audit(
                "tool_not_in_effective_set",
                json!({"toolCallId": tool_call.id, "tool": call.name, "target": output["error"]["requestedTool"]}),
            );
            self.state.emit(Event::ToolCallStarted {
                session_id: self.session_id.clone(),
                agent_id: self.owner_agent_id().map(str::to_owned),
                tool_call_id: tool_call.id.clone(),
                tool_name: call.name.clone(),
                input: crate::security::redacted(call.arguments.clone()),
                created_at: Some(tool_call.created_at.clone()),
            });
            self.finish(&tool_call.id, ToolCallStatus::Failed, &output);
            return Ok(output);
        }
        self.audit(
            "tool_call",
            json!({"toolCallId": tool_call.id, "tool": call.name, "risk": risk.level.as_str()}),
        );

        let approved_readable_file = if call.name == "file_read" && risk.level == RiskLevel::High {
            let file = call
                .arguments
                .get("path")
                .and_then(Value::as_str)
                .and_then(|path| dunce::canonicalize(path).ok())
                .filter(|file| file.is_file());
            let Some(file) = file else {
                let output = json!({
                    "rejected": true,
                    "riskLevel": "blocked",
                    "reason": "external file is no longer available",
                });
                self.finish(&tool_call.id, ToolCallStatus::Rejected, &output);
                return Ok(output);
            };
            risk.reason = format!("读取工作区外的文件，需要明确批准: {}", file.display());
            Some(file)
        } else {
            None
        };
        let approval_pattern = approved_readable_file.as_ref().map_or_else(
            || self.approval_pattern(call),
            |file| format!("file_read:external-file:{}", file.to_string_lossy()),
        );

        if self.ctx.plan_mode() && !plan::plan_mode_allows(call, risk.level) {
            let output = json!({
                "rejected": true,
                "riskLevel": "blocked",
                "reason": "tool is unavailable while plan mode is active; call plan_mode with action=exit before changing the workspace",
            });
            self.finish(&tool_call.id, ToolCallStatus::Rejected, &output);
            return Ok(output);
        }

        // 3. Gate by risk level.
        match risk.level {
            RiskLevel::Blocked => {
                let output = json!({
                    "rejected": true,
                    "riskLevel": "blocked",
                    "reason": risk.reason,
                });
                self.finish(&tool_call.id, ToolCallStatus::Rejected, &output);
                return Ok(output);
            }
            RiskLevel::Low => {}
            RiskLevel::Medium | RiskLevel::High => {
                let mode = self
                    .state
                    .approval_mode_for_session(&self.session_id)
                    .map_err(|error| {
                        AgentError::Checkpoint(format!(
                            "cannot read session approval policy: {error}"
                        ))
                    })?;
                let binding = self.approval_binding(call, &approval_pattern);
                let origin = self.router.origin(&call.name);
                let class = match &origin {
                    Some(miniq_tools::ToolOrigin::Plugin { .. }) => approval::ToolClass::Extension,
                    _ => approval::ToolClass::Builtin,
                };
                let rule = self.state.approval_rules.check(&binding);
                let verdict = approval::decide_approval(&approval::ApprovalCtx {
                    mode,
                    policy: self.permission_policy,
                    risk: risk.level,
                    class,
                    allowed_for_session: self
                        .state
                        .is_allowed_for_session(&self.session_id, &approval_pattern),
                    rule,
                    non_preapprovable: false,
                    restricted_tool: mode == miniq_protocol::ApprovalMode::RestrictedAuto
                        && origin == Some(miniq_tools::ToolOrigin::Builtin)
                        && (approval::restricted_process_operation(&call.name, &call.arguments)
                            || approval::restricted_document_statistics_operation(
                                &call.name,
                                &call.arguments,
                            )),
                });
                match verdict {
                    approval::Verdict::Allow => {}
                    approval::Verdict::Deny(reason) => {
                        let output = json!({
                            "rejected": true,
                            "riskLevel": risk.level.as_str(),
                            "reason": reason,
                        });
                        self.finish(&tool_call.id, ToolCallStatus::Rejected, &output);
                        return Ok(output);
                    }
                    approval::Verdict::Ask => {
                        let _ = self.state.store.update_tool_call_status(
                            &tool_call.id,
                            ToolCallStatus::WaitingApproval,
                        );
                        let approved = self
                            .request_approval(
                                call,
                                &tool_call.id,
                                &risk,
                                &approval_pattern,
                                &binding,
                            )
                            .await?;
                        if !approved {
                            let output = json!({
                                "rejected": true,
                                "riskLevel": risk.level.as_str(),
                                "reason": "user rejected the operation",
                            });
                            self.finish(&tool_call.id, ToolCallStatus::Rejected, &output);
                            return Ok(output);
                        }
                    }
                }
            }
        }

        // 4. Execute.
        self.run_tool_call(
            call,
            &tool_call.id,
            &tool_call.created_at,
            approved_readable_file,
        )
        .await
    }
}

#[cfg(test)]
mod tests;
