use futures_util::{future::BoxFuture, stream::FuturesUnordered, StreamExt};
use miniq_models::{ChatMessage, ToolCallRequest};
use serde_json::Value;

use crate::{tool_batch, AgentError, ToolExecutionMode, ToolExecutor};

// Bound both concurrent work and the results retained before the stream commits.
const MAX_READS: usize = 4;
type ReadResult = Result<Value, AgentError>;

pub(super) struct StreamingReads<'a> {
    open: bool,
    pending: FuturesUnordered<BoxFuture<'a, (usize, ReadResult)>>,
    results: Vec<Option<ReadResult>>,
}

impl<'a> StreamingReads<'a> {
    pub fn new(open: bool) -> Self {
        Self {
            open,
            pending: FuturesUnordered::new(),
            results: Vec::new(),
        }
    }

    pub fn offer(&mut self, executor: &'a dyn ToolExecutor, call: &ToolCallRequest) {
        if !self.open || self.results.len() == MAX_READS {
            return;
        }
        let read = (executor.execution_mode(call) == ToolExecutionMode::Parallel)
            .then(|| executor.prepare_streaming_read(call))
            .flatten();
        let Some(read) = read else {
            // Even ordinarily parallel calls may have side effects. No later
            // read can overtake a tool the executor declined to run early.
            self.open = false;
            return;
        };
        let index = self.results.len();
        self.results.push(None);
        self.pending
            .push(Box::pin(async move { (index, read.await) }));
    }

    pub async fn progress(&mut self) {
        let (index, result) = self.pending.next().await.expect("pending streaming read");
        self.results[index] = Some(result);
    }

    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn admitted(&self) -> bool {
        !self.results.is_empty()
    }

    pub async fn finish(
        mut self,
        executor: &dyn ToolExecutor,
        calls: &[ToolCallRequest],
    ) -> (Vec<ChatMessage>, bool) {
        while self.has_pending() {
            self.progress().await;
        }
        let mut cancelled = false;
        let messages = self
            .results
            .into_iter()
            .zip(calls)
            .map(
                |(result, call)| match result.expect("drained streaming read") {
                    Ok(output) => tool_batch::complete(executor, call, output),
                    Err(AgentError::Cancelled) => {
                        cancelled = true;
                        tool_batch::unfinished(call, true)
                    }
                    Err(error) => tool_batch::failed(call, error),
                },
            )
            .collect();
        (messages, cancelled)
    }
}

#[cfg(test)]
mod tests;
