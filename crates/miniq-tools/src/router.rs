//! Tool trait and router.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

use async_trait::async_trait;
use miniq_models::{ChatAudio, ChatImage, ToolSpec};
use miniq_sandbox::Risk;
use serde_json::Value;
use thiserror::Error;

/// Credentials and defaults for media endpoints. The key never enters a tool
/// schema or model-visible result; it is only used by the host HTTP client.
#[derive(Clone, Default)]
pub struct MediaConfig {
    pub base_url: String,
    pub api_key: String,
    pub image_model: String,
    pub video_model: String,
    pub tts_model: String,
    pub transcription_model: String,
    pub music_model: String,
    /// Shared channel metadata cache. It never contains provider credentials.
    pub capabilities: Option<Arc<crate::MediaCapabilityRegistry>>,
}

pub use miniq_models::{ProviderMediaReference, ProviderMediaUploader};

#[derive(Debug, Error)]
pub enum ToolError {
    #[error("unknown tool: {0}")]
    UnknownTool(String),
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("sandbox denied: {0}")]
    SandboxDenied(String),
    #[error("execution failed: {0}")]
    ExecutionFailed(String),
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum RegistrationError {
    #[error("tool already registered: {0}")]
    AlreadyRegistered(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolOrigin {
    Builtin,
    Plugin {
        id: String,
        runtime: String,
        version: String,
    },
}

pub type ToolCatalog = Arc<dyn Fn() -> Vec<ToolSpec> + Send + Sync>;

/// Scope for the one scheduled run that may write task memory. It is absent
/// for normal conversations, so memory writes cannot accidentally target a
/// task from another session.
#[derive(Clone)]
pub struct ScheduledTaskMemoryContext {
    pub store: Arc<miniq_memory::Store>,
    pub task_id: String,
    pub run_id: String,
    pub task_revision: i64,
}

/// Everything a tool needs to run. Tools must not reach outside this context.
#[derive(Clone)]
pub struct ToolContext {
    /// Stable default working directory for this session or child agent.
    pub workspace: PathBuf,
    pub workspace_roots: Vec<PathBuf>,
    /// Explicit user attachments, readable without granting write access or sibling access.
    readable_files: Vec<PathBuf>,
    /// Full Access explicitly allows absolute paths outside attached roots.
    external_paths_allowed: bool,
    /// Skill store; `None` = skill_read unavailable.
    pub skills: Option<Arc<miniq_skills::SkillStore>>,
    /// SQLite store for memory tools; `None` = memory tools unavailable.
    pub memory: Option<Arc<miniq_memory::Store>>,
    /// Host-selected user message; the model cannot choose or forge provenance.
    pub memory_source: Option<String>,
    pub memory_session: Option<String>,
    /// Workspace id for workspace-scoped memory.
    pub workspace_id: Option<String>,
    /// MCP bridge; `None` = mcp_call unavailable.
    pub mcp: Option<Arc<dyn crate::mcp::McpBridge>>,
    /// Processes started by background shell calls. Shared across turns so a
    /// later TaskOutput or KillShell call can address the same handle.
    pub processes: Arc<crate::process::ProcessManager>,
    /// Host-provided child-agent runtime. None outside daemon sessions.
    pub agents: Option<Arc<dyn crate::agent::AgentBridge>>,
    /// Host-provided embedded WebView driver. It must never attach to a user's browser.
    pub browser: Option<Arc<dyn crate::browser::BrowserDriver>>,
    /// Structured task graph shared by all executors in the daemon.
    pub tasks: Arc<crate::tasks::TaskManager>,
    /// Namespace used to isolate task graphs between sessions.
    pub task_scope: String,
    /// Host-owned screenshot storage, outside the model's workspace.
    pub observation_dir: PathBuf,
    /// Stable host-owned media storage for sessions without a workspace.
    pub media_root: Option<PathBuf>,
    pub cancellation: tokio_util::sync::CancellationToken,
    pub media: Option<MediaConfig>,
    /// Optional host bridge for provider media references.
    pub provider_media_uploader: Option<Arc<dyn ProviderMediaUploader>>,
    /// Plan-mode guard shared by the executor and plan_mode tool.
    plan_mode: Arc<AtomicBool>,
    pub scheduled_task: Option<ScheduledTaskMemoryContext>,
}

impl ToolContext {
    pub fn new(workspace: PathBuf) -> Self {
        Self {
            workspace_roots: vec![workspace.clone()],
            readable_files: Vec::new(),
            external_paths_allowed: false,
            workspace,
            skills: None,
            memory: None,
            memory_source: None,
            memory_session: None,
            workspace_id: None,
            mcp: None,
            processes: Arc::new(crate::process::ProcessManager::default()),
            agents: None,
            browser: None,
            tasks: Arc::new(crate::tasks::TaskManager::default()),
            task_scope: uuid::Uuid::new_v4().to_string(),
            observation_dir: std::env::temp_dir()
                .join(format!("miniq-observations-{}", uuid::Uuid::new_v4())),
            media_root: None,
            cancellation: tokio_util::sync::CancellationToken::new(),
            media: None,
            provider_media_uploader: None,
            plan_mode: Arc::new(AtomicBool::new(false)),
            scheduled_task: None,
        }
    }

    pub fn with_workspace_roots(mut self, roots: Vec<PathBuf>) -> Self {
        self.workspace_roots = roots;
        self
    }

    pub fn with_external_paths_allowed(mut self, allowed: bool) -> Self {
        self.external_paths_allowed = allowed;
        self
    }

    pub fn resolve_path(&self, requested: &str) -> Result<PathBuf, miniq_sandbox::PathError> {
        if self.external_paths_allowed && std::path::Path::new(requested).is_absolute() {
            return miniq_sandbox::resolve_external(requested);
        }
        miniq_sandbox::resolve_in_roots(&self.workspace, &self.workspace_roots, requested)
    }

    pub fn with_readable_files(mut self, files: Vec<PathBuf>) -> Self {
        self.readable_files = files;
        self
    }

    pub fn with_readable_file(mut self, file: PathBuf) -> Self {
        self.readable_files.push(file);
        self
    }

    pub fn resolve_read_path(&self, requested: &str) -> Result<PathBuf, miniq_sandbox::PathError> {
        self.resolve_path(requested).or_else(|error| {
            let path = std::path::Path::new(requested);
            if path.is_absolute() {
                if let Ok(canonical) = dunce::canonicalize(path) {
                    if canonical.is_file() && self.readable_files.contains(&canonical) {
                        return Ok(canonical);
                    }
                }
            }
            Err(error)
        })
    }

    pub fn with_mcp(mut self, mcp: Option<Arc<dyn crate::mcp::McpBridge>>) -> Self {
        self.mcp = mcp;
        self
    }

    pub fn with_observations(mut self, directory: PathBuf) -> Self {
        self.observation_dir = directory;
        self
    }

    pub fn with_media_root(mut self, directory: Option<PathBuf>) -> Self {
        self.media_root = directory;
        self
    }

    pub fn with_cancellation(mut self, token: tokio_util::sync::CancellationToken) -> Self {
        self.cancellation = token;
        self
    }

    pub fn with_media(mut self, media: Option<MediaConfig>) -> Self {
        self.media = media;
        self
    }

    pub fn with_provider_media_uploader(
        mut self,
        uploader: Option<Arc<dyn ProviderMediaUploader>>,
    ) -> Self {
        self.provider_media_uploader = uploader;
        self
    }

    pub fn with_memory(
        mut self,
        memory: Option<Arc<miniq_memory::Store>>,
        workspace_id: Option<String>,
        session_id: Option<String>,
    ) -> Self {
        self.memory = memory;
        self.memory_session = session_id;
        self.workspace_id = workspace_id;
        self
    }

    pub fn with_memory_source(mut self, source: Option<String>) -> Self {
        self.memory_source = source;
        self
    }

    pub fn with_scheduled_task(mut self, task: Option<ScheduledTaskMemoryContext>) -> Self {
        self.scheduled_task = task;
        self
    }

    pub fn with_skills(mut self, skills: Option<Arc<miniq_skills::SkillStore>>) -> Self {
        self.skills = skills;
        self
    }

    pub fn with_processes(mut self, processes: Arc<crate::process::ProcessManager>) -> Self {
        self.processes = processes;
        self
    }

    pub fn with_agents(mut self, agents: Option<Arc<dyn crate::agent::AgentBridge>>) -> Self {
        self.agents = agents;
        self
    }

    pub fn with_browser(mut self, browser: Option<Arc<dyn crate::browser::BrowserDriver>>) -> Self {
        self.browser = browser;
        self
    }

    pub fn with_tasks(
        mut self,
        tasks: Arc<crate::tasks::TaskManager>,
        task_scope: impl Into<String>,
    ) -> Self {
        self.tasks = tasks;
        self.task_scope = task_scope.into();
        self
    }

    pub fn plan_mode(&self) -> bool {
        self.plan_mode.load(Ordering::SeqCst)
    }

    pub fn set_plan_mode(&self, active: bool) {
        self.plan_mode.store(active, Ordering::SeqCst);
    }
}

#[async_trait]
pub trait Tool: Send + Sync {
    fn name(&self) -> &str;
    fn description(&self) -> &str;
    /// JSON Schema for the tool input object.
    fn parameters_schema(&self) -> Value;
    /// Risk of executing `input` in `ctx` (checked before execution).
    fn evaluate_risk(&self, ctx: &ToolContext, input: &Value) -> Risk;
    /// Execute. Input has already been risk-checked by the router; path
    /// containment must still be enforced here.
    async fn execute(&self, ctx: &ToolContext, input: Value) -> Result<Value, ToolError>;

    /// A successful blocking wait may time out while its owned task is still
    /// pending. Only side-effect-free waits may opt out of loop detection;
    /// failed, completed and nonblocking calls must return false.
    fn is_pending_wait(&self, _input: &Value, _output: &Value) -> bool {
        false
    }

    /// Only the producing tool may attach host-owned images to its result.
    fn output_images(&self, _ctx: &ToolContext, _output: &Value) -> Vec<ChatImage> {
        Vec::new()
    }

    /// Only the producing tool may attach host-owned audio clips to its result.
    fn output_audios(&self, _ctx: &ToolContext, _output: &Value) -> Vec<ChatAudio> {
        Vec::new()
    }

    /// Stateful tools scope session approvals to their actually observed target.
    fn approval_scope(&self, _ctx: &ToolContext, _input: &Value) -> Option<String> {
        None
    }

    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: self.name().to_string(),
            description: self.description().to_string(),
            parameters: self.parameters_schema(),
        }
    }
}

pub struct ToolRouter {
    tools: Arc<RwLock<BTreeMap<String, RegisteredTool>>>,
    next_id: std::sync::atomic::AtomicU64,
}

struct RegisteredTool {
    id: u64,
    tool: Arc<dyn Tool>,
    origin: ToolOrigin,
}

pub struct RegistrationHandle {
    tools: Arc<RwLock<BTreeMap<String, RegisteredTool>>>,
    name: String,
    id: u64,
    disposed: bool,
}

impl Default for ToolRouter {
    fn default() -> Self {
        Self::new()
    }
}

impl ToolRouter {
    pub fn new() -> Self {
        Self {
            tools: Arc::new(RwLock::new(BTreeMap::new())),
            next_id: std::sync::atomic::AtomicU64::new(1),
        }
    }

    pub fn register(&self, tool: Arc<dyn Tool>) -> Result<RegistrationHandle, RegistrationError> {
        self.register_inner(tool, ToolOrigin::Builtin)
    }

    pub fn register_plugin(
        &self,
        tool: Arc<dyn Tool>,
        id: String,
        runtime: String,
        version: String,
    ) -> Result<RegistrationHandle, RegistrationError> {
        self.register_inner(
            tool,
            ToolOrigin::Plugin {
                id,
                runtime,
                version,
            },
        )
    }

    pub fn register_builtin(&self, tool: Arc<dyn Tool>) -> Result<(), RegistrationError> {
        let name = tool.name().to_string();
        let id = self
            .next_id
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut tools = self.tools.write().unwrap();
        if tools.contains_key(&name) {
            return Err(RegistrationError::AlreadyRegistered(name));
        }
        tools.insert(
            name,
            RegisteredTool {
                id,
                tool,
                origin: ToolOrigin::Builtin,
            },
        );
        Ok(())
    }

    fn register_inner(
        &self,
        tool: Arc<dyn Tool>,
        origin: ToolOrigin,
    ) -> Result<RegistrationHandle, RegistrationError> {
        let name = tool.name().to_string();
        let id = self
            .next_id
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut tools = self.tools.write().unwrap();
        if tools.contains_key(&name) {
            return Err(RegistrationError::AlreadyRegistered(name));
        }
        tools.insert(name.clone(), RegisteredTool { id, tool, origin });
        Ok(RegistrationHandle {
            tools: Arc::clone(&self.tools),
            name,
            id,
            disposed: false,
        })
    }

    pub fn specs(&self) -> Vec<ToolSpec> {
        self.tools
            .read()
            .unwrap()
            .values()
            .map(|entry| entry.tool.spec())
            .collect()
    }

    pub fn catalog(&self) -> ToolCatalog {
        let tools = Arc::downgrade(&self.tools);
        Arc::new(move || {
            tools
                .upgrade()
                .map(|tools| {
                    tools
                        .read()
                        .unwrap()
                        .values()
                        .map(|entry| entry.tool.spec())
                        .collect()
                })
                .unwrap_or_default()
        })
    }

    pub fn get(&self, name: &str) -> Option<Arc<dyn Tool>> {
        self.tools
            .read()
            .unwrap()
            .get(name)
            .map(|entry| Arc::clone(&entry.tool))
    }

    pub fn resolve_registered_name(&self, requested: &str) -> Option<String> {
        let tools = self.tools.read().unwrap();
        if tools.contains_key(requested) {
            return Some(requested.to_string());
        }
        let mut matches = tools
            .keys()
            .filter(|name| name.replace('.', "_") == requested);
        let resolved = matches.next()?.clone();
        matches.next().is_none().then_some(resolved)
    }

    pub fn origin(&self, name: &str) -> Option<ToolOrigin> {
        self.tools
            .read()
            .unwrap()
            .get(name)
            .map(|entry| entry.origin.clone())
    }

    /// Evaluate risk without executing.
    pub fn evaluate(
        &self,
        ctx: &ToolContext,
        name: &str,
        input: &Value,
    ) -> Result<Risk, ToolError> {
        let tool = self
            .get(name)
            .ok_or_else(|| ToolError::UnknownTool(name.to_string()))?;
        Ok(tool.evaluate_risk(ctx, input))
    }

    /// Execute a tool. Risk gating and approval are the caller's job; this
    /// only dispatches.
    pub async fn dispatch(
        &self,
        ctx: &ToolContext,
        name: &str,
        input: Value,
    ) -> Result<Value, ToolError> {
        let tool = self
            .get(name)
            .ok_or_else(|| ToolError::UnknownTool(name.to_string()))?;
        tool.execute(ctx, input).await
    }
}

impl RegistrationHandle {
    pub fn dispose(mut self) {
        if !self.disposed {
            let mut tools = self.tools.write().unwrap();
            if tools
                .get(&self.name)
                .is_some_and(|entry| entry.id == self.id)
            {
                tools.remove(&self.name);
            }
            self.disposed = true;
        }
    }
}

impl Drop for RegistrationHandle {
    fn drop(&mut self) {
        if !self.disposed {
            let mut tools = self.tools.write().unwrap();
            if tools
                .get(&self.name)
                .is_some_and(|entry| entry.id == self.id)
            {
                tools.remove(&self.name);
            }
        }
    }
}

/// Helper: deserialize tool input with a uniform error.
pub(crate) fn parse_input<T: serde::de::DeserializeOwned>(input: Value) -> Result<T, ToolError> {
    serde_json::from_value(input).map_err(|e| ToolError::InvalidInput(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TestTool(&'static str);

    #[async_trait]
    impl Tool for TestTool {
        fn name(&self) -> &str {
            self.0
        }
        fn description(&self) -> &str {
            "test"
        }
        fn parameters_schema(&self) -> Value {
            serde_json::json!({"type": "object"})
        }
        fn evaluate_risk(&self, _ctx: &ToolContext, _input: &Value) -> Risk {
            Risk {
                level: miniq_protocol::RiskLevel::Low,
                reason: "test".into(),
            }
        }
        async fn execute(&self, _ctx: &ToolContext, _input: Value) -> Result<Value, ToolError> {
            Ok(Value::Null)
        }
    }

    #[test]
    fn registrations_are_ordered_and_revocable() {
        let router = ToolRouter::new();
        let first = router.register(Arc::new(TestTool("zeta"))).unwrap();
        let second = router.register(Arc::new(TestTool("alpha"))).unwrap();
        assert_eq!(
            router
                .specs()
                .iter()
                .map(|s| s.name.as_str())
                .collect::<Vec<_>>(),
            ["alpha", "zeta"]
        );
        second.dispose();
        assert_eq!(router.specs().len(), 1);
        drop(first);
        assert!(router.specs().is_empty());
    }

    #[test]
    fn duplicate_names_are_rejected_including_builtins() {
        let router = ToolRouter::new();
        router.register_builtin(Arc::new(TestTool("same"))).unwrap();
        let error = match router.register(Arc::new(TestTool("same"))) {
            Ok(_) => panic!("duplicate tool registration must fail"),
            Err(error) => error,
        };
        assert_eq!(error, RegistrationError::AlreadyRegistered("same".into()));
    }

    #[test]
    fn resolves_provider_wire_names_only_when_unambiguous() {
        let router = ToolRouter::new();
        let dotted = router
            .register(Arc::new(TestTool("dev.miniq.fixture.run")))
            .unwrap();

        assert_eq!(
            router.resolve_registered_name("dev.miniq.fixture.run"),
            Some("dev.miniq.fixture.run".into())
        );
        assert_eq!(
            router.resolve_registered_name("dev_miniq_fixture_run"),
            Some("dev.miniq.fixture.run".into())
        );

        let underscored = router
            .register(Arc::new(TestTool("dev_miniq_fixture_run")))
            .unwrap();
        assert_eq!(
            router.resolve_registered_name("dev_miniq_fixture_run"),
            Some("dev_miniq_fixture_run".into())
        );

        let ambiguous = router
            .register(Arc::new(TestTool("dev_miniq.fixture.run")))
            .unwrap();
        assert_eq!(
            router.resolve_registered_name("dev_miniq_fixture_run"),
            Some("dev_miniq_fixture_run".into())
        );

        drop(ambiguous);
        drop(underscored);
        drop(dotted);
    }

    #[test]
    fn rejects_ambiguous_non_exact_wire_names() {
        let router = ToolRouter::new();
        let first = router
            .register(Arc::new(TestTool("dev.miniq_fixture.run")))
            .unwrap();
        let second = router
            .register(Arc::new(TestTool("dev_miniq.fixture.run")))
            .unwrap();

        assert_eq!(
            router.resolve_registered_name("dev_miniq_fixture_run"),
            None
        );

        drop(second);
        drop(first);
    }
}
