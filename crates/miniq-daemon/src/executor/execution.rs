//! Independent built-in tools run in parallel. Stateful calls remain barriers.

use futures_util::future::BoxFuture;
use miniq_agent::{AgentError, ToolExecutionMode};
use miniq_models::ToolCallRequest;
use miniq_protocol::RiskLevel;
use miniq_tools::ToolOrigin;
use serde_json::{json, Value};

use super::{plan, SessionToolExecutor};

impl SessionToolExecutor {
    pub(super) fn prepare_repository_read(
        &self,
        call: &ToolCallRequest,
    ) -> Option<BoxFuture<'_, Result<Value, AgentError>>> {
        use crate::hooks::HookEvent;

        // Git commands, extension tools and read-only shell calls can have
        // side effects. Only canonical, built-in filesystem reads qualify.
        if !matches!(
            call.name.as_str(),
            "file_read" | "file_list" | "file_glob" | "file_grep"
        ) || !matches!(self.router.origin(&call.name), Some(ToolOrigin::Builtin))
            || !call.arguments.is_object()
        {
            return None;
        }
        let path = match call.arguments.get("path") {
            Some(Value::String(path)) => path.as_str(),
            None if call.name != "file_read" => ".",
            Some(Value::Null) if matches!(call.name.as_str(), "file_glob" | "file_grep") => ".",
            _ => return None,
        };
        // Relative paths cannot use external-file approvals or the full-access
        // absolute-path shortcut. Require the primary workspace and avoid
        // blocking reads of special files such as FIFOs.
        if std::path::Path::new(path).is_absolute() {
            return None;
        }
        let root = dunce::canonicalize(&self.ctx.workspace).ok()?;
        let target = self.ctx.resolve_path(path).ok()?;
        let expected_type = if call.name == "file_read" {
            target.is_file()
        } else {
            target.is_dir()
        };
        if !target.starts_with(root) || !expected_type {
            return None;
        }
        let risk = self
            .router
            .evaluate(&self.ctx, &call.name, &call.arguments)
            .ok()?;
        if risk.level != RiskLevel::Low
            || self.effective_set_rejection(call).is_some()
            || (self.ctx.plan_mode() && !plan::plan_mode_allows(call, risk.level))
        {
            return None;
        }
        {
            let settings = self.state.settings.lock().unwrap();
            let name = Some(call.name.as_str());
            if settings.features.hooks.enabled()
                && settings.hooks.iter().any(|hook| {
                    hook.applies_to(HookEvent::PreToolUse, name)
                        || hook.applies_to(HookEvent::PostToolUse, name)
                })
            {
                return None;
            }
        }

        let call = call.clone();
        Some(Box::pin(async move {
            if self.cancel.is_cancelled() {
                return Err(AgentError::Cancelled);
            }
            let row = self.persist_pending_call(&call)?;
            self.audit(
                "tool_call",
                json!({"toolCallId": row.id, "tool": call.name, "risk": risk.level.as_str()}),
            );
            // Hook eligibility is fixed at admission. Do not launch a hook
            // whose configuration was added during this read.
            self.run_tool_call(&call, &row.id, &row.created_at, None, false)
                .await
        }))
    }
}

pub(super) fn mode(name: &str, arguments: &Value, origin: Option<ToolOrigin>) -> ToolExecutionMode {
    if !matches!(origin, Some(ToolOrigin::Builtin)) {
        return ToolExecutionMode::Sequential;
    }
    match name {
        // These calls share mutable files, session state, process cursors, or UI targets.
        "file_write"
        | "file_edit"
        | "file_patch"
        | "apply_patch"
        | "notebook_edit"
        | "doc_write"
        | "create_chart_artifact"
        | "memory_write"
        | "memory_forget"
        | "scheduled_task_memory_write"
        | "task_update"
        | "task_create"
        | "task_item_update"
        | "plan_mode"
        | "ask_user"
        | "browser_automation"
        | "app_automation"
        | "computer_use"
        | "process_output"
        | "process_input"
        | "process_resize"
        | "process_kill"
        | "agent_message"
        | "mcp_call" => ToolExecutionMode::Sequential,
        "http_request"
            if !matches!(
                arguments.get("method").and_then(Value::as_str),
                None | Some("GET" | "HEAD" | "OPTIONS")
            ) =>
        {
            ToolExecutionMode::Sequential
        }
        _ => ToolExecutionMode::Parallel,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn builtins_default_to_parallel_but_extensions_do_not() {
        for name in [
            "shell_run",
            "shell_batch",
            "web_search",
            "web_fetch",
            "agent_run",
        ] {
            assert_eq!(
                mode(name, &json!({}), Some(ToolOrigin::Builtin)),
                ToolExecutionMode::Parallel
            );
        }
        assert_eq!(
            mode("unknown", &json!({}), None),
            ToolExecutionMode::Sequential
        );
        assert_eq!(
            mode(
                "extension",
                &json!({}),
                Some(ToolOrigin::Plugin {
                    id: "fixture".into(),
                    runtime: "node".into(),
                    version: "1".into(),
                })
            ),
            ToolExecutionMode::Sequential
        );
    }

    #[test]
    fn writes_and_shared_targets_remain_barriers() {
        for name in [
            "file_write",
            "file_edit",
            "create_chart_artifact",
            "task_update",
            "browser_automation",
            "ask_user",
            "process_output",
            "mcp_call",
        ] {
            assert_eq!(
                mode(name, &json!({}), Some(ToolOrigin::Builtin)),
                ToolExecutionMode::Sequential
            );
        }
        for method in ["GET", "HEAD", "OPTIONS"] {
            assert_eq!(
                mode(
                    "http_request",
                    &json!({"method":method}),
                    Some(ToolOrigin::Builtin)
                ),
                ToolExecutionMode::Parallel
            );
        }
        for method in ["POST", "PUT", "PATCH", "DELETE"] {
            assert_eq!(
                mode(
                    "http_request",
                    &json!({"method":method}),
                    Some(ToolOrigin::Builtin)
                ),
                ToolExecutionMode::Sequential
            );
        }
    }
}
