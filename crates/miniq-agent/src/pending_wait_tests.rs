use super::*;
use miniq_models::mock::MockProvider;
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};

struct WaitExecutor {
    calls: AtomicUsize,
    cancel: CancellationToken,
    cancel_after: usize,
}

#[async_trait]
impl ToolExecutor for WaitExecutor {
    fn specs(&self) -> Vec<ToolSpec> {
        Vec::new()
    }

    fn is_pending_wait(&self, call: &ToolCallRequest, output: &Value) -> bool {
        call.name == "wait" && output["pending"] == true
    }

    async fn execute(&self, call: &ToolCallRequest) -> Result<Value, AgentError> {
        if self.calls.fetch_add(1, Ordering::SeqCst) + 1 == self.cancel_after {
            self.cancel.cancel();
        }
        Ok(json!({"pending": call.arguments["pending"] == true}))
    }
}

fn turns(count: usize, pending: bool, mixed: bool) -> Vec<Vec<ChatDelta>> {
    (0..count)
        .map(|index| {
            let mut calls = vec![ChatDelta::ToolCall(ToolCallRequest {
                id: format!("wait-{index}"),
                name: "wait".into(),
                arguments: json!({"pending": pending}),
            })];
            if mixed {
                calls.push(ChatDelta::ToolCall(ToolCallRequest {
                    id: format!("write-{index}"),
                    name: "write".into(),
                    arguments: json!({}),
                }));
            }
            calls
        })
        .collect()
}

async fn run(provider: &MockProvider, executor: &WaitExecutor) -> Result<TurnOutcome, AgentError> {
    let (events, receiver) = tokio::sync::mpsc::channel(1);
    drop(receiver);
    run_turn(
        provider,
        executor,
        Vec::new(),
        events,
        executor.cancel.clone(),
    )
    .await
}

fn executor(cancel_after: usize) -> WaitExecutor {
    WaitExecutor {
        calls: AtomicUsize::new(0),
        cancel: CancellationToken::new(),
        cancel_after,
    }
}

#[tokio::test]
async fn pending_blocking_waits_continue_until_completion() {
    let mut responses = turns(10, true, false);
    responses.push(vec![ChatDelta::Text("done".into())]);
    let provider = MockProvider::new(responses);
    let executor = executor(usize::MAX);
    assert_eq!(run(&provider, &executor).await.unwrap().final_text, "done");
    assert_eq!(executor.calls.load(Ordering::SeqCst), 10);
}

#[tokio::test]
async fn batches_of_pending_blocking_waits_can_continue() {
    let mut responses = turns(8, true, false);
    for (index, response) in responses.iter_mut().enumerate() {
        response.push(ChatDelta::ToolCall(ToolCallRequest {
            id: format!("other-wait-{index}"),
            name: "wait".into(),
            arguments: json!({"pending": true, "id": "other"}),
        }));
    }
    responses.push(vec![ChatDelta::Text("done".into())]);
    let provider = MockProvider::new(responses);
    let executor = executor(usize::MAX);
    assert_eq!(run(&provider, &executor).await.unwrap().final_text, "done");
    assert_eq!(executor.calls.load(Ordering::SeqCst), 16);
}

#[tokio::test]
async fn pending_blocking_waits_remain_cancellable() {
    let provider = MockProvider::new(turns(10, true, false));
    let executor = executor(8);
    assert!(matches!(
        run(&provider, &executor).await,
        Err(AgentError::Cancelled)
    ));
    assert_eq!(executor.calls.load(Ordering::SeqCst), 8);
}

#[tokio::test]
async fn pending_blocking_waits_still_respect_explicit_step_budgets() {
    let provider = MockProvider::new(turns(8, true, false));
    let executor = executor(usize::MAX);
    let (events, receiver) = tokio::sync::mpsc::channel(1);
    drop(receiver);
    let result = run_turn_with_limits(
        &provider,
        &executor,
        Vec::new(),
        events,
        executor.cancel.clone(),
        RunLimits {
            max_steps: Some(4),
            ..RunLimits::default()
        },
    )
    .await;
    assert!(matches!(
        result,
        Err(AgentError::StepLimitExceeded { steps: 4 })
    ));
    assert_eq!(executor.calls.load(Ordering::SeqCst), 4);
}

#[tokio::test]
async fn completed_waits_and_mixed_mutations_still_stop() {
    for (pending, mixed) in [(false, false), (true, true)] {
        let provider = MockProvider::new(turns(5, pending, mixed));
        let executor = executor(usize::MAX);
        assert!(matches!(
            run(&provider, &executor).await,
            Err(AgentError::RepeatedToolLoop { repetitions: 4 })
        ));
        assert_eq!(
            executor.calls.load(Ordering::SeqCst),
            if mixed { 6 } else { 3 }
        );
    }
}
