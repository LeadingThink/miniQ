//! miniq-tools: built-in tools and the ToolRouter.
//!
//! Tools expose their capability through the [`Tool`] trait and are invoked
//! exclusively through [`ToolRouter`], which validates input, evaluates risk
//! and dispatches. Approval and persistence are handled by the caller (the
//! daemon) around `dispatch`.

mod agent;
mod agent_result;
mod agent_wait;
mod app;
mod apply_patch;
mod apply_patch_diff;
mod browser;
mod catalog;
mod chart_artifact;
#[cfg(feature = "desktop")]
mod computer;
#[cfg(not(feature = "desktop"))]
#[path = "computer/headless.rs"]
mod computer;
mod desktop_lock;
mod doc;
mod edit;
mod file;
mod git;
mod http;
mod interact;
mod line_ending;
mod mcp;
mod media;
mod media_binaries;
mod media_capabilities;
mod memory;
mod native;
mod notebook;
mod observation;
mod patch;
mod pdf_visual;
mod plan_mode;
mod process;
mod router;
mod scheduled_task_memory;
mod search;
mod shell;
mod skill;
mod tasks;
mod video_visual;
mod visual;
mod web;
mod web_search;

#[cfg(test)]
mod workspace_roots_tests;

pub use agent::{
    AgentBridge, AgentMessageRequest, AgentMessageTool, AgentRunRequest, AgentRunTool,
};
pub use agent_result::AgentResultTool;
pub use agent_wait::AgentWaitTool;
pub use app::AppAutomationTool;
pub use apply_patch::{affected_paths as apply_patch_affected_paths, ApplyPatchTool};
pub use browser::{
    BrowserAutomationTool, BrowserCapabilities, BrowserDriver, BrowserDriverRequest,
    BrowserDriverResponse,
};
pub use catalog::ToolSearchTool;
pub use computer::{desktop_permissions, request_desktop_permission, ComputerUseTool};
pub use doc::{DocReadTool, DocWriteTool};
pub use edit::FileEditTool;
pub use file::{FileListTool, FileReadTool, FileWriteTool};
pub use git::{GitDiffTool, GitStatusTool};
pub use http::HttpRequestTool;
pub use interact::{validate_ask_user_input, AskUserTool, TaskUpdateTool};
pub use mcp::{McpBridge, McpCallTool, MCP_LIST_TOOLS};
pub use media::{
    decorate_media_specs, EditImageTool, GenerateImageTool, GenerateMusicTool, GenerateVideoTool,
    GetMusicClipsTool, GetMusicGenerationTool, GetVideoGenerationTool, SynthesizeSpeechTool,
    TranscribeAudioTool,
};
pub use media_binaries::{
    ensure_managed_ffmpeg_in, resolve_installed_ffmpeg, video_tools_status, FfmpegPaths,
};
pub use media_capabilities::{
    MediaCapabilityRegistry, MediaCapabilitySnapshot, MEDIA_REFRESH_INTERVAL_SECS,
};
pub use memory::{
    MemoryForgetTool, MemoryProjectReadTool, MemoryReadTool, MemorySearchTool, MemoryWriteTool,
};
pub use native::{
    adapt_native_tool_call, canonical_name as canonical_native_tool_name, native_aliases,
    AdaptedToolCall, NativeToolError,
};
pub use notebook::NotebookEditTool;
pub use observation::{observation_path, MAX_OBSERVATION_BYTES};
pub use patch::FilePatchTool;
pub use pdf_visual::ViewPdfTool;
pub use plan_mode::PlanModeTool;
pub use process::{
    ProcessInputTool, ProcessKillTool, ProcessManager, ProcessOutputTool, ProcessResizeTool,
    TerminalLaunch, TerminalOutputRequest,
};
pub use router::{
    MediaConfig, ProviderMediaReference, ProviderMediaUploader, RegistrationError,
    RegistrationHandle, ScheduledTaskMemoryContext, Tool, ToolCatalog, ToolContext, ToolError,
    ToolOrigin, ToolRouter,
};
pub use scheduled_task_memory::ScheduledTaskMemoryWriteTool;
pub use search::{FileGlobTool, FileGrepTool};
pub use shell::{ShellBatchTool, ShellRunTool};
pub use skill::{SkillReadTool, SkillSearchTool};
pub use tasks::{TaskCreateTool, TaskGetTool, TaskItemUpdateTool, TaskListTool, TaskManager};
pub use video_visual::ViewVideoTool;
pub use visual::ViewImageTool;
pub use web::WebFetchTool;
pub use web_search::WebSearchTool;

/// Hosts that identify a tool call as network-bound for approval scoping.
pub use web::url_host;

/// Router with the full default toolset. Risk gating and approvals are
/// enforced per call by the executor, not by membership in this set.
pub fn default_router() -> ToolRouter {
    let router = ToolRouter::new();
    let tools: Vec<std::sync::Arc<dyn Tool>> = vec![
        std::sync::Arc::new(FileReadTool),
        std::sync::Arc::new(ViewImageTool),
        std::sync::Arc::new(ViewPdfTool),
        std::sync::Arc::new(ViewVideoTool),
        std::sync::Arc::new(FileListTool),
        std::sync::Arc::new(FileWriteTool),
        std::sync::Arc::new(FileEditTool),
        std::sync::Arc::new(FileGlobTool),
        std::sync::Arc::new(FileGrepTool),
        std::sync::Arc::new(ShellRunTool),
        std::sync::Arc::new(ShellBatchTool),
        std::sync::Arc::new(GitStatusTool),
        std::sync::Arc::new(GitDiffTool),
        std::sync::Arc::new(WebFetchTool),
        std::sync::Arc::new(WebSearchTool),
        std::sync::Arc::new(SkillSearchTool),
        std::sync::Arc::new(SkillReadTool),
        std::sync::Arc::new(DocReadTool),
        std::sync::Arc::new(DocWriteTool),
        std::sync::Arc::new(chart_artifact::CreateChartArtifactTool),
        std::sync::Arc::new(TaskUpdateTool),
        std::sync::Arc::new(AskUserTool),
        std::sync::Arc::new(HttpRequestTool),
        std::sync::Arc::new(FilePatchTool),
        std::sync::Arc::new(ApplyPatchTool),
        std::sync::Arc::new(NotebookEditTool),
        std::sync::Arc::new(AgentRunTool),
        std::sync::Arc::new(AgentMessageTool),
        std::sync::Arc::new(PlanModeTool),
        std::sync::Arc::new(TaskCreateTool),
        std::sync::Arc::new(TaskGetTool),
        std::sync::Arc::new(TaskListTool),
        std::sync::Arc::new(TaskItemUpdateTool),
        std::sync::Arc::new(ProcessOutputTool),
        std::sync::Arc::new(ProcessInputTool),
        std::sync::Arc::new(ProcessResizeTool),
        std::sync::Arc::new(AgentWaitTool),
        std::sync::Arc::new(AgentResultTool),
        std::sync::Arc::new(ProcessKillTool),
        std::sync::Arc::new(MemorySearchTool),
        std::sync::Arc::new(MemoryWriteTool),
        std::sync::Arc::new(MemoryReadTool),
        std::sync::Arc::new(MemoryForgetTool),
        std::sync::Arc::new(MemoryProjectReadTool),
        std::sync::Arc::new(memory::ConversationHistoryTool),
        std::sync::Arc::new(ScheduledTaskMemoryWriteTool),
        std::sync::Arc::new(McpCallTool),
        std::sync::Arc::new(BrowserAutomationTool::default()),
        #[cfg(feature = "desktop")]
        std::sync::Arc::new(ComputerUseTool::default()),
        #[cfg(all(feature = "desktop", target_os = "macos"))]
        std::sync::Arc::new(AppAutomationTool::default()),
        std::sync::Arc::new(GenerateImageTool),
        std::sync::Arc::new(EditImageTool),
        std::sync::Arc::new(GenerateVideoTool),
        std::sync::Arc::new(GetVideoGenerationTool),
        std::sync::Arc::new(SynthesizeSpeechTool),
        std::sync::Arc::new(TranscribeAudioTool),
        std::sync::Arc::new(GenerateMusicTool),
        std::sync::Arc::new(GetMusicGenerationTool),
        std::sync::Arc::new(GetMusicClipsTool),
    ];
    for tool in tools {
        router
            .register_builtin(tool)
            .expect("unique built-in tool name");
    }
    let catalog = router.catalog();
    router
        .register_builtin(std::sync::Arc::new(ToolSearchTool::new(catalog)))
        .expect("unique built-in tool name");
    router
}
