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
            let path = artifact_path(executor, path);
            if let Ok(artifact) =
                executor
                    .state
                    .store
                    .create_artifact(&executor.session_id, &path, kind, title)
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
                register_media_artifact(executor, path, kind, title);
            }
        }
        "get_music_clips" => {
            if let Some(audio_files) = output.get("audioFiles").and_then(Value::as_array) {
                for audio in audio_files {
                    let Some(path) = audio.get("path").and_then(Value::as_str) else {
                        continue;
                    };
                    let title = std::path::Path::new(path)
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("生成音乐");
                    register_media_artifact(executor, path, "audio", title);
                }
            }
        }
        _ => {}
    }
}

fn register_media_artifact(executor: &SessionToolExecutor, path: &str, kind: &str, title: &str) {
    let path = artifact_path(executor, path);
    if let Ok(artifact) =
        executor
            .state
            .store
            .create_artifact(&executor.session_id, &path, kind, title)
    {
        executor.state.emit(Event::ArtifactCreated {
            session_id: executor.session_id.clone(),
            artifact,
        });
    }
}

/// Persist a native path so clients without a workspace root can still request
/// the generated file. Relative media paths are resolved against the executor's
/// effective working directory, or the daemon process directory for a recent
/// session whose working directory is intentionally empty.
fn artifact_path(executor: &SessionToolExecutor, path: &str) -> String {
    let requested = std::path::Path::new(path);
    if requested.is_absolute() {
        return path.to_owned();
    }
    let requested = requested
        .strip_prefix(std::path::Path::new(".miniq/media"))
        .unwrap_or(requested);
    let base = executor
        .ctx
        .media_root
        .clone()
        .or_else(|| {
            (!executor.ctx.workspace.as_os_str().is_empty()).then(|| executor.ctx.workspace.clone())
        })
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
    base.join(requested).to_string_lossy().into_owned()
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

#[cfg(test)]
mod tests {
    use super::*;
    use miniq_models::{mock::MockProvider, ToolCallRequest};
    use miniq_tools::ToolContext;
    use serde_json::json;
    use std::sync::Arc;
    use tempfile::tempdir;
    use tokio_util::sync::CancellationToken;

    #[test]
    fn music_clips_register_all_audio_files_as_artifacts() {
        let directory = tempdir().unwrap();
        let store = miniq_memory::Store::open_in_memory().unwrap();
        let workspace = store
            .create_workspace(directory.path().to_str().unwrap(), "workspace")
            .unwrap();
        let session = store.create_session(&workspace.id, "music").unwrap();
        let state = crate::state::AppState::new(
            store,
            "token".into(),
            Arc::new(MockProvider::new(Vec::new())),
        );
        let router = state.router.clone();
        let executor = SessionToolExecutor {
            state,
            session_id: session.id.clone(),
            router,
            ctx: ToolContext::new(directory.path().to_path_buf()),
            cancel: CancellationToken::new(),
            permission_policy: super::super::PermissionPolicy::Inherit,
            review_plan: Default::default(),
        };
        let call = ToolCallRequest {
            id: "music-1".into(),
            name: "get_music_clips".into(),
            arguments: json!({"clip_ids":["clip-1", "clip-2"]}),
        };
        let mut output = json!({
            "audioFiles":[
                {"path": directory.path().join("one.mp3").to_string_lossy()},
                {"path": directory.path().join("two.mp3").to_string_lossy()}
            ]
        });
        after_success(&executor, &call, &mut output);

        let artifacts = executor.state.store.list_artifacts(&session.id).unwrap();
        assert_eq!(artifacts.len(), 2);
        assert!(artifacts.iter().all(|artifact| artifact.kind == "audio"));
        assert_eq!(
            artifacts
                .iter()
                .map(|artifact| artifact.path.as_str())
                .collect::<Vec<_>>(),
            vec![
                directory.path().join("one.mp3").to_str().unwrap(),
                directory.path().join("two.mp3").to_str().unwrap()
            ]
        );
    }

    #[test]
    fn recent_session_artifacts_get_an_absolute_path() {
        let directory = tempdir().unwrap();
        let store = miniq_memory::Store::open_in_memory().unwrap();
        let workspace = store.create_workspace("", "最近").unwrap();
        let session = store.create_session(&workspace.id, "recent").unwrap();
        let state = crate::state::AppState::new(
            store,
            "token".into(),
            Arc::new(MockProvider::new(Vec::new())),
        );
        let router = state.router.clone();
        let executor = SessionToolExecutor {
            state,
            session_id: session.id.clone(),
            router,
            ctx: ToolContext::new(directory.path().to_path_buf()),
            cancel: CancellationToken::new(),
            permission_policy: super::super::PermissionPolicy::Inherit,
            review_plan: Default::default(),
        };
        let path = artifact_path(&executor, ".miniq/media/image.png");
        assert_eq!(path, directory.path().join("image.png").to_string_lossy());
    }
}
