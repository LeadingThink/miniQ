use super::*;
use crate::{run_turn_with_limits, CheckpointStore, RunLimits, ToolExecutionMode, TurnCheckpoint};
use async_trait::async_trait;
use futures_util::stream;
use miniq_models::{
    ChatDelta, CompletionRequest, DeltaStream, ModelProvider, ProviderError, ToolSpec,
};
use serde_json::json;
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Default)]
struct Checkpoints(Mutex<Vec<TurnCheckpoint>>);

#[async_trait]
impl CheckpointStore for Checkpoints {
    async fn save(&self, checkpoint: TurnCheckpoint) -> Result<(), AgentError> {
        self.0.lock().unwrap().push(checkpoint);
        Ok(())
    }
}

type Deltas = Vec<Result<ChatDelta, ProviderError>>;
struct Scripted {
    enabled: bool,
    attempts: Mutex<VecDeque<Deltas>>,
    trace: Arc<Mutex<Vec<String>>>,
}

#[async_trait]
impl ModelProvider for Scripted {
    fn prefers_streaming_tools(&self) -> bool {
        self.enabled
    }

    fn describe(&self) -> String {
        "streaming-reads-fixture".into()
    }

    async fn stream_complete(&self, _: CompletionRequest) -> Result<DeltaStream, ProviderError> {
        let deltas = self
            .attempts
            .lock()
            .unwrap()
            .pop_front()
            .expect("extra request");
        let trace = self.trace.clone();
        Ok(Box::pin(stream::iter(deltas).then(move |delta| {
            let trace = trace.clone();
            async move {
                if !matches!(&delta, Ok(ChatDelta::ToolCall(_))) {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    trace.lock().unwrap().push("stream-tail".into());
                }
                delta
            }
        })))
    }
}

struct Executor(Arc<Mutex<Vec<String>>>);

#[async_trait]
impl ToolExecutor for Executor {
    fn specs(&self) -> Vec<ToolSpec> {
        Vec::new()
    }

    fn execution_mode(&self, call: &ToolCallRequest) -> ToolExecutionMode {
        if call.name == "write" {
            ToolExecutionMode::Sequential
        } else {
            ToolExecutionMode::Parallel
        }
    }

    fn prepare_streaming_read(&self, call: &ToolCallRequest) -> Option<BoxFuture<'_, ReadResult>> {
        let id = call.id.clone();
        (call.name == "file_read").then(|| -> BoxFuture<'_, ReadResult> {
            Box::pin(async move {
                // Complete out of order to exercise result pairing.
                if id == "a" {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                self.0.lock().unwrap().push(format!("early:{id}"));
                Ok(json!({"read":id}))
            })
        })
    }

    async fn execute(&self, call: &ToolCallRequest) -> ReadResult {
        self.0.lock().unwrap().push(format!("batch:{}", call.id));
        Ok(json!({"batch":call.id}))
    }
}

fn call(id: &str, name: &str) -> Result<ChatDelta, ProviderError> {
    Ok(ChatDelta::ToolCall(ToolCallRequest {
        id: id.into(),
        name: name.into(),
        arguments: json!({"path":id}),
    }))
}

async fn run(
    enabled: bool,
    attempts: Vec<Deltas>,
) -> (
    Result<crate::TurnOutcome, AgentError>,
    Vec<String>,
    Arc<Checkpoints>,
) {
    let trace = Arc::new(Mutex::new(Vec::new()));
    let provider = Scripted {
        enabled,
        attempts: Mutex::new(attempts.into()),
        trace: trace.clone(),
    };
    let executor = Executor(trace.clone());
    let checkpoints = Arc::new(Checkpoints::default());
    let (tx, _rx) = tokio::sync::mpsc::channel(64);
    let outcome = run_turn_with_limits(
        &provider,
        &executor,
        vec![],
        tx,
        CancellationToken::new(),
        RunLimits {
            checkpoint: Some(checkpoints.clone()),
            ..RunLimits::default()
        },
    )
    .await;
    assert!(provider.attempts.lock().unwrap().is_empty());
    let trace = trace.lock().unwrap().clone();
    (outcome, trace, checkpoints)
}

fn finished() -> Deltas {
    vec![Ok(ChatDelta::Text("done".into())), Ok(ChatDelta::Finished)]
}

#[tokio::test(start_paused = true)]
async fn streaming_read_prefix_is_early_and_checkpointed_in_call_order() {
    for enabled in [true, false] {
        let (outcome, trace, snapshots) = run(
            enabled,
            vec![
                vec![
                    call("a", "file_read"),
                    call("b", "file_read"),
                    call("w", "write"),
                    call("c", "file_read"),
                    Ok(ChatDelta::Finished),
                ],
                finished(),
            ],
        )
        .await;
        if enabled {
            assert_eq!(
                &trace[..5],
                ["early:b", "early:a", "stream-tail", "batch:w", "batch:c"]
            );
        } else {
            assert_eq!(trace[0], "stream-tail");
            let mut parallel = [&trace[1], &trace[2]];
            parallel.sort();
            assert_eq!(parallel.map(String::as_str), ["batch:a", "batch:b"]);
            assert_eq!(&trace[3..5], ["batch:w", "batch:c"]);
        }
        let appended = outcome.unwrap().appended;
        assert_eq!(
            appended
                .iter()
                .filter_map(|message| message.tool_call_id.as_deref())
                .collect::<Vec<_>>(),
            ["a", "b", "w", "c"]
        );
        if enabled {
            let saved = snapshots.0.lock().unwrap();
            assert_eq!(saved[0].history[1].content, json!({"read":"a"}).to_string());
            assert_eq!(saved[0].history[2].content, json!({"read":"b"}).to_string());
            assert!(saved[0].history[3].content.contains("unknown"));
            assert!(saved[0].history[4].content.contains("not_started"));
        }
    }
}

#[tokio::test(start_paused = true)]
async fn parallel_but_unsafe_call_closes_early_dispatch_and_can_retry() {
    let (outcome, trace, _) = run(
        true,
        vec![
            vec![
                call("s", "shell_run"),
                call("r", "file_read"),
                Err(ProviderError::IncompleteStream),
            ],
            finished(),
        ],
    )
    .await;
    assert_eq!(outcome.unwrap().final_text, "done");
    assert_eq!(trace, ["stream-tail", "stream-tail", "stream-tail"]);
}

#[tokio::test(start_paused = true)]
async fn failed_stream_discards_tentative_read_and_retries_in_committed_order() {
    let (outcome, trace, snapshots) = run(
        true,
        vec![
            vec![
                call("b", "file_read"),
                call("aborted-write", "write"),
                Err(ProviderError::IncompleteStream),
            ],
            vec![
                call("w", "write"),
                call("b", "file_read"),
                Ok(ChatDelta::Finished),
            ],
            finished(),
        ],
    )
    .await;
    assert_eq!(outcome.unwrap().final_text, "done");
    assert_eq!(
        &trace[..5],
        [
            "early:b",
            "stream-tail",
            "stream-tail",
            "batch:w",
            "batch:b"
        ]
    );
    let saved = snapshots.0.lock().unwrap();
    assert!(saved
        .iter()
        .flat_map(|snapshot| &snapshot.history)
        .all(|message| {
            message
                .tool_calls
                .iter()
                .all(|call| call.id != "aborted-write")
                && message.tool_call_id.as_deref() != Some("aborted-write")
        }));
}

#[tokio::test(start_paused = true)]
async fn early_admission_has_a_fixed_per_response_limit() {
    let mut deltas = (0..MAX_READS + 2)
        .map(|i| call(&i.to_string(), "file_read"))
        .collect::<Vec<_>>();
    deltas.push(Ok(ChatDelta::Finished));
    let (outcome, trace, _) = run(true, vec![deltas, finished()]).await;
    assert!(outcome.is_ok());
    assert!(trace[..MAX_READS]
        .iter()
        .all(|entry| entry.starts_with("early:")));
    assert_eq!(trace[MAX_READS], "stream-tail");
    let mut remaining = [&trace[MAX_READS + 1], &trace[MAX_READS + 2]];
    remaining.sort();
    assert_eq!(remaining.map(String::as_str), ["batch:4", "batch:5"]);
}

#[tokio::test(start_paused = true)]
async fn retry_of_later_step_preserves_committed_write_and_read_results() {
    let (outcome, trace, _) = run(
        true,
        vec![
            vec![
                call("b", "file_read"),
                call("w", "write"),
                Ok(ChatDelta::Finished),
            ],
            vec![Err(ProviderError::IncompleteStream)],
            finished(),
        ],
    )
    .await;
    assert_eq!(
        trace,
        [
            "early:b",
            "stream-tail",
            "batch:w",
            "stream-tail",
            "stream-tail",
            "stream-tail"
        ]
    );
    let appended = outcome.unwrap().appended;
    let results = appended
        .iter()
        .filter(|message| message.tool_call_id.is_some())
        .collect::<Vec<_>>();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].content, json!({"read":"b"}).to_string());
    assert_eq!(results[1].content, json!({"batch":"w"}).to_string());
}
