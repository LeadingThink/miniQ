use miniq_models::ToolCallRequest;
use miniq_protocol::Event;
use serde_json::Value;

use super::SessionToolExecutor;

pub(super) fn after_success(
    executor: &SessionToolExecutor,
    call: &ToolCallRequest,
    output: &mut Value,
) {
    crate::turn_continuation::note_process(
        &executor.state,
        &crate::turn_continuation::key(&executor.session_id, executor.owner_agent_id()),
        matches!(
            call.name.as_str(),
            "shell_run" | "shell_batch" | "terminal_start"
        ),
        output,
    );
    match call.name.as_str() {
        "conversation_history" => {
            // Apply the same credential filtering before forwarding another session's text
            // to the model that we apply when persisting tool results.
            crate::security::redact_sensitive(output);
        }
        "task_update" => {
            let tasks: Vec<miniq_protocol::PlanTask> = call
                .arguments
                .get("tasks")
                .and_then(|tasks| serde_json::from_value(tasks.clone()).ok())
                .unwrap_or_default();
            publish_plan(executor, tasks, super::plan_review::ReviewPlan::Checklist);
        }
        "task_create" | "task_item_update" => {
            if let Some(tasks) = super::plan::task_graph_plan(output) {
                publish_plan(
                    executor,
                    tasks,
                    super::plan_review::ReviewPlan::Graph(output["tasks"].clone()),
                );
            }
        }
        "create_chart_artifact" => {
            if let Some(artifact) = output
                .as_object_mut()
                .and_then(|fields| fields.remove("artifact"))
                .and_then(|metadata| serde_json::from_value(metadata).ok())
            {
                executor.state.emit(Event::ArtifactCreated {
                    session_id: executor.session_id.clone(),
                    artifact,
                });
            }
        }
        "doc_write" => {
            let path = output.get("path").and_then(Value::as_str).unwrap_or("");
            let kind = output.get("kind").and_then(Value::as_str).unwrap_or("");
            let title = output.get("title").and_then(Value::as_str).unwrap_or(path);
            if let Ok(artifact) =
                executor
                    .state
                    .store
                    .create_artifact(&executor.session_id, path, kind, title)
            {
                executor.state.emit(Event::ArtifactCreated {
                    session_id: executor.session_id.clone(),
                    artifact,
                });
            }
        }
        "generate_image" | "edit_image" | "synthesize_speech" => {
            if let Some(path) = output.get("path").and_then(Value::as_str) {
                let kind = output
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("media");
                let title = std::path::Path::new(path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("生成媒体");
                if let Ok(artifact) =
                    executor
                        .state
                        .store
                        .create_artifact(&executor.session_id, path, kind, title)
                {
                    executor.state.emit(Event::ArtifactCreated {
                        session_id: executor.session_id.clone(),
                        artifact,
                    });
                }
            }
        }
        _ => {}
    }
}

fn publish_plan(
    executor: &SessionToolExecutor,
    tasks: Vec<miniq_protocol::PlanTask>,
    source: super::plan_review::ReviewPlan,
) {
    // Child plans remain in their tool evidence; they must not replace the
    // parent's top-level checklist.
    if executor
        .ctx
        .agents
        .as_ref()
        .and_then(|bridge| bridge.owner_agent_id())
        .is_some()
    {
        return;
    }
    match executor
        .state
        .store
        .set_session_plan(&executor.session_id, &tasks)
    {
        Ok(anchor_message_id) => {
            *executor
                .review_plan
                .lock()
                .expect("plan review mutex poisoned") = Some(source);
            executor.state.emit(Event::PlanUpdated {
                session_id: executor.session_id.clone(),
                tasks,
                anchor_message_id,
            });
        }
        Err(error) => tracing::error!(%error, "could not persist the session plan"),
    }
}
