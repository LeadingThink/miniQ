use super::*;
use miniq_models::{mock::MockProvider, ChatDelta};
use miniq_tools::{AgentBridge, AgentMessageRequest, AgentRunRequest, ToolError};
use std::sync::Arc;
use std::time::Duration;

struct PendingAgent;

#[async_trait]
impl AgentBridge for PendingAgent {
    async fn run(&self, _: AgentRunRequest) -> Result<Value, ToolError> {
        unreachable!()
    }
    async fn stop(&self, _: &str) -> Result<Value, ToolError> {
        unreachable!()
    }
    async fn send(&self, _: AgentMessageRequest) -> Result<Value, ToolError> {
        unreachable!()
    }
    async fn output(&self, _: &str, block: bool, timeout: Duration) -> Result<Value, ToolError> {
        if block {
            tokio::time::sleep(timeout).await;
        }
        Ok(json!({"status":"running"}))
    }
}

fn executor(directory: &std::path::Path) -> SessionToolExecutor {
    let store = miniq_memory::Store::open_in_memory().unwrap();
    let workspace = store
        .create_workspace(directory.to_str().unwrap(), "workspace")
        .unwrap();
    let session = store.create_session(&workspace.id, "wait").unwrap();
    let state = AppState::new(
        store,
        "token".into(),
        Arc::new(MockProvider::new(Vec::new())),
    );
    SessionToolExecutor {
        router: state.router.clone(),
        state,
        session_id: session.id,
        ctx: ToolContext::new(directory.into()).with_agents(Some(Arc::new(PendingAgent))),
        cancel: CancellationToken::new(),
        permission_policy: PermissionPolicy::Inherit,
        review_plan: Default::default(),
    }
}

#[tokio::test]
async fn pending_waits_work_through_canonical_and_native_entries() {
    for (name, arguments) in [
        ("agent_wait", json!({"ids":["agent_slow"],"timeoutMs":1})),
        ("wait_agent", json!({"ids":["agent_slow"],"timeout_ms":1})),
    ] {
        let directory = tempfile::tempdir().unwrap();
        let executor = executor(directory.path());
        let mut turns: Vec<_> = (0..8)
            .map(|index| {
                vec![ChatDelta::ToolCall(ToolCallRequest {
                    id: format!("wait-{index}"),
                    name: name.into(),
                    arguments: arguments.clone(),
                })]
            })
            .collect();
        turns.push(vec![ChatDelta::Text("wait finished".into())]);
        let provider = MockProvider::new(turns);
        let (events, receiver) = tokio::sync::mpsc::channel(1);
        drop(receiver);
        let outcome = miniq_agent::run_turn(
            &provider,
            &executor,
            Vec::new(),
            events,
            executor.cancel.clone(),
        )
        .await
        .unwrap();
        assert_eq!(outcome.final_text, "wait finished");
        let calls = executor
            .state
            .store
            .list_tool_calls(&executor.session_id)
            .unwrap();
        assert_eq!(calls.len(), 8);
        assert!(calls
            .iter()
            .all(|call| call.status == ToolCallStatus::Succeeded));
        assert!(!outcome
            .appended
            .iter()
            .any(|message| message.content.contains("repeatedToolLoop")));
    }
}

#[test]
fn wait_classification_normalizes_native_aliases_without_exempting_mutations() {
    let directory = tempfile::tempdir().unwrap();
    let executor = executor(directory.path());
    let pending = json!({"status":{},"timed_out":true});
    let running = json!({"shellId":"shell_1","status":"running","ok":true});
    for (name, arguments, output, expected) in [
        (
            "TaskOutput",
            json!({"task_id":"agent_1","block":true}),
            pending.clone(),
            true,
        ),
        (
            "TaskOutput",
            json!({"task_id":"shell_1","block":true}),
            running.clone(),
            true,
        ),
        (
            "write_stdin",
            json!({"session_id":"shell_1","chars":""}),
            running.clone(),
            true,
        ),
        (
            "write_stdin",
            json!({"session_id":"shell_1","chars":"run\n"}),
            running.clone(),
            false,
        ),
        (
            "TaskOutput",
            json!({"task_id":"shell_1","block":false}),
            running,
            false,
        ),
        (
            "wait_agent",
            json!({"ids":["agent_1"],"timeout_ms":0}),
            pending.clone(),
            false,
        ),
        (
            "wait_agent",
            json!({"ids":["agent_1"],"unknown":true}),
            pending.clone(),
            false,
        ),
        ("file_write", json!({}), pending, false),
    ] {
        let call = ToolCallRequest {
            id: "call".into(),
            name: name.into(),
            arguments,
        };
        assert_eq!(
            executor.is_pending_wait(&call, &output),
            expected,
            "{call:?}"
        );
    }
}
