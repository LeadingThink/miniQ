//! Managed Claude-compatible child agents and background lifecycle.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use miniq_agent::{run_turn_with_limits, RunLimits};
use miniq_models::ChatMessage;
use miniq_tools::{AgentBridge, AgentMessageRequest, AgentRunRequest, ToolContext, ToolError};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

pub(crate) use crate::agent_task_manager::AgentTaskManager;
use crate::agent_task_manager::{AgentRecord, MessageDisposition};
use crate::agent_worktree::{self, AgentWorktree};
use crate::executor::{PermissionPolicy, SessionToolExecutor};
use crate::state::AppState;

const MAX_AGENT_DEPTH: usize = 3;

#[derive(Clone)]
pub(crate) struct DaemonAgentBridge {
    pub state: AppState,
    pub session_id: String,
    pub workspace: PathBuf,
    pub workspace_roots: Vec<PathBuf>,
    pub workspace_id: String,
    pub depth: usize,
    pub agent_id: Option<String>,
    pub cancel: CancellationToken,
}

impl DaemonAgentBridge {
    async fn execute_agent(
        &self,
        record: Arc<AgentRecord>,
        request: AgentRunRequest,
        history: Vec<ChatMessage>,
        workspace: PathBuf,
        worktree: Option<AgentWorktree>,
    ) {
        if let Err(error) = self
            .execute_agent_inner(
                record.clone(),
                request,
                history,
                workspace,
                worktree.clone(),
            )
            .await
        {
            if let Err(cleanup) = self
                .state
                .agent_tasks
                .finalize_worktree(&record, worktree)
                .await
            {
                tracing::error!(agent_id = record.id, %cleanup, "agent cleanup persistence failed");
            }
            self.state.agent_tasks.fail_start(&record, &error).await;
        }
    }

    async fn execute_agent_inner(
        &self,
        record: Arc<AgentRecord>,
        request: AgentRunRequest,
        mut history: Vec<ChatMessage>,
        workspace: PathBuf,
        worktree: Option<AgentWorktree>,
    ) -> Result<(), ToolError> {
        let cancel = self.state.agent_tasks.cancel_token(&record).await;
        let config = self
            .state
            .provider_config_for_agent(&self.session_id, request.model.as_deref())
            .map_err(|error| ToolError::ExecutionFailed(error.to_string()))?;
        let memory_generation = self
            .state
            .store
            .memory_generation()
            .map_err(|error| ToolError::ExecutionFailed(error.to_string()))?;
        self.state
            .agent_tasks
            .bind_model_context(
                &record,
                &mut history,
                crate::memory::context_identity(
                    crate::session_models::model_identity(config.as_ref()),
                    memory_generation,
                ),
            )
            .await?;
        let media = config
            .as_ref()
            .map(|config| self.state.media_config_for(config));
        let provider = Arc::new(crate::memory::MemoryProvider::for_tools(
            self.state.provider_from_config(config),
            self.state.clone(),
            &self.session_id,
            memory_generation,
        ));
        history.push(ChatMessage::user(request.prompt.clone()));
        loop {
            let turn_id = miniq_memory::new_id("turn");
            let continuation_key =
                crate::turn_continuation::key(&self.session_id, Some(&record.id));
            crate::turn_continuation::begin(&self.state, &continuation_key);
            let observed = crate::observed_provider::ObservedProvider::new(
                provider.clone(),
                self.state.store.clone(),
                self.session_id.clone(),
                Some(record.id.clone()),
                turn_id.clone(),
                None,
            );
            self.state
                .agent_tasks
                .save_history(&record, history.clone())
                .await?;
            let executor = SessionToolExecutor {
                state: self.state.clone(),
                session_id: self.session_id.clone(),
                router: self.state.router.clone(),
                ctx: self.child_context(
                    workspace.clone(),
                    &record.id,
                    cancel.clone(),
                    worktree.is_some(),
                    media.clone(),
                ),
                cancel: cancel.clone(),
                permission_policy: permission_policy(&request),
                review_plan: Default::default(),
            };
            if request.mode.as_deref() == Some("plan") {
                executor.ctx.set_plan_mode(true);
            }
            let (events, mut receiver) = tokio::sync::mpsc::channel(128);
            let progress_state = self.state.clone();
            let progress_record = record.clone();
            let progress_cancel = cancel.clone();
            let drain = tokio::spawn(async move {
                while let Some(event) = receiver.recv().await {
                    if let miniq_agent::AgentEvent::ContextCompacted {
                        estimated_tokens_before,
                        estimated_tokens_after,
                    } = &event
                    {
                        crate::agent_progress::record_compaction(
                            &progress_state,
                            &progress_record.session_id,
                            Some(&progress_record.id),
                            &turn_id,
                            *estimated_tokens_before,
                            *estimated_tokens_after,
                        );
                    }
                    if let Some(progress) = crate::agent_progress::from_event(event) {
                        crate::agent_progress::record_retry(
                            &progress_state,
                            &progress_record.session_id,
                            Some(&progress_record.id),
                            &progress,
                        );
                        if let Err(error) = progress_state
                            .agent_tasks
                            .update_progress(&progress_record, progress)
                            .await
                        {
                            progress_cancel.cancel();
                            return Err(error);
                        }
                    }
                }
                Ok::<(), ToolError>(())
            });
            let outcome = run_turn_with_limits(
                &observed,
                &executor,
                history,
                events,
                cancel.clone(),
                RunLimits {
                    verify_completion: true,
                    checkpoint: Some(Arc::new(crate::turn_checkpoint::AgentCheckpoint {
                        manager: self.state.agent_tasks.clone(),
                        record: record.clone(),
                    })),
                    ..RunLimits::default()
                },
            )
            .await;
            drain
                .await
                .map_err(|error| ToolError::ExecutionFailed(error.to_string()))??;
            match outcome {
                Ok(outcome) => {
                    crate::turn_continuation::end(&self.state, &continuation_key);
                    let next = self
                        .state
                        .agent_tasks
                        .finish_turn(&record, outcome.final_text, outcome.provider_history)
                        .await?;
                    let Some(next_history) = next else {
                        self.state
                            .agent_tasks
                            .finalize_worktree(&record, worktree)
                            .await?;
                        self.state.agent_tasks.complete(&record).await?;
                        return Ok(());
                    };
                    history = next_history;
                }
                Err(error) => {
                    crate::turn_continuation::end(&self.state, &continuation_key);
                    self.state
                        .agent_tasks
                        .finalize_worktree(&record, worktree)
                        .await?;
                    self.state.agent_tasks.finish_error(&record, &error).await?;
                    return Ok(());
                }
            }
        }
    }

    pub(crate) fn child_context(
        &self,
        workspace: PathBuf,
        agent_id: &str,
        cancel: CancellationToken,
        isolated: bool,
        media: Option<miniq_tools::MediaConfig>,
    ) -> ToolContext {
        let roots = self.child_roots(&workspace, isolated);
        let external_paths_allowed = self
            .state
            .approval_mode_for_session(&self.session_id)
            .is_ok_and(crate::executor::approval::external_paths_allowed);
        ToolContext::new(workspace.clone())
            .with_provider_media_uploader(
                media
                    .as_ref()
                    .and_then(|media| crate::provider_media::for_media(media, cancel.clone())),
            )
            .with_media(media)
            .with_workspace_roots(roots.clone())
            .with_external_paths_allowed(external_paths_allowed)
            .with_readable_files(
                self.state
                    .store
                    .list_messages(&self.session_id)
                    .unwrap_or_default()
                    .iter()
                    .flat_map(|message| &message.attachments)
                    .map(|attachment| PathBuf::from(&attachment.path))
                    .collect(),
            )
            .with_observations(self.state.observations_dir.clone())
            .with_skills(Some(self.state.skills.clone()))
            .with_memory(
                Some(self.state.store.clone()),
                Some(self.workspace_id.clone()),
                Some(self.session_id.clone()),
            )
            .with_mcp(self.state.mcp_bridge())
            .with_processes(self.state.processes.clone())
            .with_browser(Some(Arc::new(crate::browser_driver::DaemonBrowserDriver {
                state: self.state.clone(),
                session_id: self.session_id.clone(),
            })))
            .with_tasks(
                self.state.tasks.clone(),
                format!("{}:{agent_id}", self.session_id),
            )
            .with_agents(Some(Arc::new(Self {
                state: self.state.clone(),
                session_id: self.session_id.clone(),
                workspace,
                workspace_roots: roots,
                workspace_id: self.workspace_id.clone(),
                depth: self.depth + 1,
                agent_id: Some(agent_id.to_owned()),
                cancel,
            })))
    }

    fn child_roots(&self, workspace: &std::path::Path, isolated: bool) -> Vec<PathBuf> {
        if !isolated {
            return self.workspace_roots.clone();
        }
        // Even a worktree inside an attached parent must not grant the source checkout.
        let mut roots = vec![workspace.to_path_buf()];
        roots.extend(
            self.workspace_roots
                .iter()
                .filter(|root| {
                    !self.workspace.starts_with(root) && !root.starts_with(&self.workspace)
                })
                .cloned(),
        );
        roots
    }

    async fn resolve_workspace(
        &self,
        id: &str,
        record: &AgentRecord,
        request: &AgentRunRequest,
    ) -> Result<(PathBuf, Option<AgentWorktree>), ToolError> {
        if request.isolation.as_deref() == Some("worktree") {
            if let Some(worktree) = self.state.agent_tasks.worktree(record).await {
                agent_worktree::validate(&worktree, &self.workspace, &self.workspace_roots).await?;
                return Ok((worktree.path.clone(), Some(worktree)));
            }
            let worktree = agent_worktree::create(&self.workspace, id).await?;
            let path = worktree.path.clone();
            self.state
                .agent_tasks
                .set_worktree(record, worktree.clone())
                .await?;
            return Ok((path, Some(worktree)));
        }

        let workspace = match request.cwd.as_deref() {
            Some(cwd) => {
                let full_access = self
                    .state
                    .approval_mode_for_session(&self.session_id)
                    .is_ok_and(crate::executor::approval::external_paths_allowed);
                if full_access && std::path::Path::new(cwd).is_absolute() {
                    miniq_sandbox::resolve_external(cwd)
                } else {
                    miniq_sandbox::resolve_in_roots(&self.workspace, &self.workspace_roots, cwd)
                }
                .map_err(|error| ToolError::SandboxDenied(error.to_string()))?
            }
            None => self.workspace.clone(),
        };
        if !workspace.is_dir() {
            return Err(ToolError::InvalidInput(format!(
                "agent cwd is not a directory: {}",
                workspace.display()
            )));
        }
        Ok((workspace, None))
    }

    /// Map a written model name to an exact catalog ID before any agent
    /// record exists. Unknown names fail fast with the closest IDs.
    async fn resolve_requested_model(
        &self,
        request: &mut AgentRunRequest,
    ) -> Result<(), ToolError> {
        let Some(requested) = request.model.clone() else {
            return Ok(());
        };
        let Some(config) = self
            .state
            .provider_config_for_session(&self.session_id, None)
            .map_err(|error| ToolError::ExecutionFailed(error.to_string()))?
        else {
            return Ok(());
        };
        let Some(catalog) = crate::model_resolution::chat_models(&config).await else {
            return Ok(());
        };
        match crate::model_resolution::resolve(&requested, &catalog) {
            crate::model_resolution::Resolution::Resolved(id) => {
                request.model = Some(id);
                Ok(())
            }
            unresolved => Err(ToolError::InvalidInput(
                crate::model_resolution::unresolved_message(&requested, &unresolved),
            )),
        }
    }

    async fn run_managed(&self, mut request: AgentRunRequest) -> Result<Value, ToolError> {
        let activity = self
            .state
            .activity
            .enter()
            .map_err(|error| ToolError::ExecutionFailed(error.message))?;
        if self.cancel.is_cancelled() {
            return Err(ToolError::ExecutionFailed(
                "parent agent is cancelled".into(),
            ));
        }
        if self.depth >= MAX_AGENT_DEPTH {
            return Err(ToolError::ExecutionFailed(format!(
                "agent nesting limit reached ({MAX_AGENT_DEPTH})"
            )));
        }
        request.validate()?;
        if request.resume.is_none() {
            if request.model.is_some() {
                self.resolve_requested_model(&mut request).await?;
            } else {
                let selection = self
                    .state
                    .store
                    .session_model_settings(&self.session_id)
                    .map_err(|error| ToolError::ExecutionFailed(error.to_string()))?;
                request.model = Some(crate::session_models::child_model(&selection).0.to_owned());
            }
        }
        let cancel = self.cancel.child_token();
        let max_subagents = self
            .state
            .settings
            .lock()
            .unwrap()
            .agent_preferences
            .max_subagents;
        let (id, record, resumed_history) = match request.resume.clone() {
            Some(resume) => {
                self.state
                    .agent_tasks
                    .prepare_resume_with_limit(
                        &self.session_id,
                        &resume,
                        &mut request,
                        cancel,
                        max_subagents,
                    )
                    .await?
            }
            None => {
                let (id, record) = self
                    .state
                    .agent_tasks
                    .create_with_limit(
                        &self.session_id,
                        self.agent_id.as_deref(),
                        &request,
                        cancel,
                        max_subagents,
                    )
                    .await?;
                (id, record, Vec::new())
            }
        };
        if let Err(error) = validate_permission_mode(&self.state, &self.session_id, &request) {
            self.state.agent_tasks.fail_start(&record, &error).await;
            return Err(error);
        }
        let (workspace, worktree) = match self.resolve_workspace(&id, &record, &request).await {
            Ok(workspace) => workspace,
            Err(error) => {
                self.state.agent_tasks.fail_start(&record, &error).await;
                return Err(error);
            }
        };
        let mut history = resumed_history;
        {
            let roots = self
                .child_roots(&workspace, worktree.is_some())
                .into_iter()
                .map(|root| root.to_string_lossy().into_owned())
                .collect::<Vec<_>>();
            let role = format!(
                "You are a miniQ child agent of type '{}'. Default working directory: '{}'. \
                 Authorized project directories: {:?}. Use absolute paths for the other attached \
                 directories. Complete the delegated task and return a concise result to the parent. \
                 All tool calls remain subject to miniQ approvals and attached-directory sandboxing.",
                request.subagent_type.as_deref().unwrap_or("general-purpose"),
                workspace.display(),
                roots
            );
            // A child agent works in the same project, so it must obey the same
            // project instructions. Reuse the parent's section set instead of
            // re-reading the same files for every delegation.
            let mut context = crate::turn_context::build(
                &self.state,
                crate::turn_context::TurnContextInput {
                    workspace_path: &workspace,
                    model: request.model.as_deref(),
                    roots: &roots,
                    skills_block: "",
                    goal: None,
                    plan: "",
                    memory_target: None,
                    external_paths_allowed: self
                        .state
                        .approval_mode_for_session(&self.session_id)
                        .map(crate::executor::approval::external_paths_allowed)
                        .unwrap_or(false),
                    side: false,
                },
            );
            let runtime = context
                .get(miniq_agent::SectionId::Runtime)
                .expect("child runtime context")
                .body();
            context.set(
                miniq_agent::SectionId::Runtime,
                format!("{runtime}\n{role}"),
            );
            crate::system_prompt::refresh_child_context(&mut history, context.render());
        }
        let running = self.state.agent_tasks.snapshot(&id, &record).await;
        let bridge = self.clone();
        let background = request.run_in_background;
        let task = async move {
            let _activity = activity;
            bridge
                .execute_agent(record, request, history, workspace, worktree)
                .await;
        };
        if background {
            tokio::spawn(task);
            return Ok(running);
        }
        task.await;
        self.state
            .agent_tasks
            .output(&self.session_id, &id, false, Duration::ZERO)
            .await
    }
}

#[async_trait]
impl AgentBridge for DaemonAgentBridge {
    fn owner_agent_id(&self) -> Option<&str> {
        self.agent_id.as_deref()
    }

    async fn run(&self, request: AgentRunRequest) -> Result<Value, ToolError> {
        let bridge = self.clone();
        // The calling tool future may be dropped on cancellation. Keep startup,
        // final state transitions, and worktree cleanup owned by the runtime.
        tokio::spawn(async move { bridge.run_managed(request).await })
            .await
            .map_err(|error| ToolError::ExecutionFailed(format!("agent task failed: {error}")))?
    }

    async fn output(&self, id: &str, block: bool, timeout: Duration) -> Result<Value, ToolError> {
        self.state
            .agent_tasks
            .output(&self.session_id, id, block, timeout)
            .await
    }

    async fn stop(&self, id: &str) -> Result<Value, ToolError> {
        self.state.agent_tasks.stop(&self.session_id, id).await
    }

    async fn send(&self, request: AgentMessageRequest) -> Result<Value, ToolError> {
        match self
            .state
            .agent_tasks
            .route_message(&self.session_id, &request.recipient, request.message)
            .await?
        {
            MessageDisposition::Queued(result) => Ok(result),
            MessageDisposition::Resume(request) => self.run(*request).await,
        }
    }
}

fn validate_permission_mode(
    state: &AppState,
    session_id: &str,
    request: &AgentRunRequest,
) -> Result<(), ToolError> {
    if request.mode.as_deref() == Some("bypassPermissions")
        && !state
            .approval_mode_for_session(session_id)
            .map(crate::executor::approval::external_paths_allowed)
            .map_err(|error| ToolError::ExecutionFailed(error.to_string()))?
    {
        return Err(ToolError::SandboxDenied(
            "bypassPermissions requires miniQ Full Access mode".into(),
        ));
    }
    Ok(())
}

fn permission_policy(request: &AgentRunRequest) -> PermissionPolicy {
    match request.mode.as_deref() {
        Some("acceptEdits") => PermissionPolicy::AcceptEdits,
        Some("dontAsk") => PermissionPolicy::DontAsk,
        _ => PermissionPolicy::Inherit,
    }
}

#[cfg(test)]
#[path = "agent_tasks_tests.rs"]
mod tests;
