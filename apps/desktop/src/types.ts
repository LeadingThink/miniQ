// Protocol types mirroring crates/miniq-protocol. Keep in sync until the
// JSON Schema -> TS generation pipeline lands.

export type SessionStatus =
  "idle" | "running" | "waiting_approval" | "cancelling" | "failed";

export type TurnPhase =
  | "preparing_context"
  | "compacting_context"
  | "requesting_model"
  | "receiving_model"
  | "waiting_retry"
  | "finalizing";

export interface TurnProgress {
  phase: TurnPhase;
  modelStep?: number;
  startedAt: string;
  retry?: { attempt: number; maxAttempts: number; delayMs: number; reason?: string };
}

export type Role = "user" | "assistant" | "system" | "tool";

export type ToolCallStatus =
  | "pending"
  | "waiting_approval"
  | "running"
  | "succeeded"
  | "failed"
  | "rejected"
  | "cancelled";

export type RiskLevel = "low" | "medium" | "high" | "blocked";

export type ApprovalStatus =
  | "pending"
  | "approved"
  | "approved_for_session"
  | "approved_always"
  | "rejected";

export interface Workspace {
  id: string;
  path: string;
  additionalPaths: string[];
  name: string;
  createdAt: string;
  updatedAt: string;
}

export interface Session {
  id: string;
  workspaceId: string;
  workingDirectory: string;
  title: string;
  status: SessionStatus;
  pinned: boolean;
  archived: boolean;
  external?: ExternalSessionLink;
  createdAt: string;
  updatedAt: string;
  /** Optional one-line preview of the latest message, when the daemon provides it. */
  preview?: string;
  /** Optional last activity time (RFC3339 string or epoch milliseconds). */
  lastActivityAt?: string | number;
  /** Optional number of completed turns. */
  turnCount?: number;
}

export type SessionGoalStatus = "active" | "completed" | "paused" | "cancelled";

export type SessionForkMode = "branch" | "side";

/** Lineage returned by `session.open` for a forked conversation. */
export interface SessionForkInfo {
  sessionId: string;
  parentSessionId: string;
  parentTitle?: string;
  anchorMessageId: string;
  mode: SessionForkMode;
  inheritedMessageCount: number;
}
export interface SessionGoal {
  sessionId: string;
  goal: string;
  status: SessionGoalStatus;
  tokenBudget: number | null;
  usedTokens: number;
  usedTimeMs: number;
  createdAt: string;
  updatedAt: string;
}

export type ScheduledTaskRunStatus = "running" | "succeeded" | "failed" | "skipped" | "cancelled";
export interface ScheduledTaskRun {
  id: string;
  taskId: string;
  sessionId: string | null;
  status: ScheduledTaskRunStatus;
  reason: string | null;
  startedAt: string;
  completedAt: string | null;
  memoryBefore: string;
  memoryAfter: string | null;
  taskRevision: number;
}

/** A user message queued while the session had an active turn. */
export interface QueuedMessage {
  id: string;
  sessionId: string;
  content: string;
  attachments?: MessageAttachment[];
  position: number;
  createdAt: string;
  /** Steered into the running turn; it starts as soon as that turn stops. */
  steered?: boolean;
}

export type ExternalProvider = "codex" | "claude_code" | "opencode";

export type ExternalContinuationMode =
  "native_resumable" | "recreate_only" | "read_only";

export interface ExternalSessionLink {
  provider: ExternalProvider;
  externalId: string;
  sourcePath: string;
  continuationMode: ExternalContinuationMode;
  importedAt: string;
  lastSyncedAt: string;
}

export interface ExternalSessionSummary {
  provider: ExternalProvider;
  externalId: string;
  title: string;
  cwd: string | null;
  sourcePath: string;
  messageCount: number;
  createdAt: string | null;
  updatedAt: string | null;
  continuationMode: ExternalContinuationMode;
}

export interface ExternalProviderStatus {
  provider: ExternalProvider;
  root: string;
  available: boolean;
  sessionCount: number;
  messageCount: number;
  error: string | null;
}

export interface ExternalScanError {
  provider: ExternalProvider;
  sourcePath: string | null;
  message: string;
}

export interface ExternalSessionScan {
  providers: ExternalProviderStatus[];
  sessions: ExternalSessionSummary[];
  errors: ExternalScanError[];
}

export type ExternalSessionScanState = "running" | "completed" | "failed";

export interface ExternalSessionScanJob {
  id: string;
  state: ExternalSessionScanState;
  result: ExternalSessionScan | null;
  failure: string | null;
}

export interface ExternalSessionSelection {
  provider: ExternalProvider;
  externalId: string;
  sourcePath: string;
  workspaceId: string | null;
}

export interface ExternalImportError {
  provider: ExternalProvider;
  externalId: string | null;
  workspaceRequired: boolean;
  message: string;
}

export interface ExternalSessionImportResult {
  importedSessionIds: string[];
  importedMessages: number;
  errors: ExternalImportError[];
}

export type ExternalSessionImportState = "running" | "completed" | "failed";

export interface ExternalSessionImportJob {
  id: string;
  state: ExternalSessionImportState;
  totalSessions: number;
  processedSessions: number;
  importedMessages: number;
  errorCount: number;
  result: ExternalSessionImportResult | null;
  failure: string | null;
}

export interface PastedTextContent {
  content: string;
  pastes: Array<{
    placeholder: string;
    text: string;
    label?: string;
  }>;
}

export interface Message {
  id: string;
  sessionId: string;
  role: Role;
  content: string;
  pastedText?: PastedTextContent;
  attachments?: MessageAttachment[];
  createdAt: string;
  turnTiming?: TurnTiming;
  /** Explicit lifecycle for assistant output; absent on legacy/imported messages. */
  assistantKind?: "commentary" | "interim" | "final" | "interrupted";
  reasoning?: string;
  /** A user message steered into a running turn; rendered inline in it. */
  steered?: boolean;
}

export interface TurnTiming {
  startedAt: string;
  completedAt?: string;
  elapsedMs?: number;
  status: "running" | "completed" | "failed" | "cancelled" | "interrupted";
  /** Client-side only: merged from the `summary` carried by turn_completed /
   * turn_failed events (the daemon never sends it inside TurnTiming). */
  summary?: TurnSummary;
}

export interface TurnSummary {
  toolCalls: number;
  failedToolCalls: number;
  filesChanged: number;
  durationMs?: number;
  status: "completed" | "failed" | "cancelled";
}

export interface AnchoredTurnTiming {
  messageId: string;
  timing: TurnTiming;
}

/** Durable outcome of the latest user turn, independent of its unread badge. */
export interface SessionTurnOutcome {
  anchorMessageId: string;
  status: string;
  error?: string;
}

export interface MessageAttachment {
  path: string;
  name: string;
  mimeType?: string;
}

export interface ToolCall {
  id: string;
  sessionId: string;
  agentId?: string;
  toolName: string;
  input: unknown;
  output?: unknown;
  status: ToolCallStatus;
  createdAt: string;
  completedAt?: string;
  payloadDeferred?: boolean;
  live?: boolean;
}

export interface HistoryCursor {
  at: string;
  id: string;
}
export interface HistoryPage {
  messages: Message[];
  toolCalls: ToolCall[];
  nextCursor: HistoryCursor | null;
  /** Visible view only: the folded work of each turn on the page. */
  processSummaries?: ProcessSummary[];
}

/** The folded work of one turn, without its records (`session.processRecords` loads them). */
export interface ProcessSummary {
  /** The user message that opened the turn; absent for rows before the first one. */
  turnId?: string;
  recordCount: number;
  toolCallCount: number;
  messageCount: number;
  statusCounts: Record<string, number>;
  fileWriteCount: number;
  firstAt?: string | null;
  lastAt?: string | null;
}

export interface Approval {
  id: string;
  sessionId: string;
  toolCallId: string;
  riskLevel: RiskLevel;
  status: ApprovalStatus;
  reason: string;
  createdAt: string;
  resolvedAt?: string;
}

export interface PlanTask {
  content: string;
  status: "pending" | "in_progress" | "completed";
}

/** The latest plan published during one user turn, anchored to that turn's user message. */
export interface TurnPlan {
  anchorMessageId: string;
  tasks: PlanTask[];
  updatedAt?: string;
}

export interface Question {
  id: string;
  sessionId: string;
  toolCallId: string;
  prompt: string;
  header?: string;
  options: string[];
  optionDescriptions?: Record<string, string>;
  multiSelect?: boolean;
  createdAt: string;
  autoContinueAfterSeconds?: number;
  defaultAnswer?: string;
}

export interface Artifact {
  id: string;
  sessionId: string;
  path: string;
  kind: string;
  title: string;
  createdAt: string;
}

export type DiffLineKind = "context" | "addition" | "deletion";

export interface DiffLine {
  kind: DiffLineKind;
  oldLine: number | null;
  newLine: number | null;
  content: string;
}

export interface DiffHunk {
  oldStart: number;
  oldLines: number;
  newStart: number;
  newLines: number;
  lines: DiffLine[];
}

export interface FileDiff {
  path: string;
  absolutePath: string;
  oldExists: boolean;
  newExists: boolean;
  binary: boolean;
  additions: number;
  deletions: number;
  hunks: DiffHunk[];
}

export interface SessionDiff {
  files: FileDiff[];
  additions: number;
  deletions: number;
}

export interface HealthStatus {
  protocolVersion: number;
  daemonVersion: string;
  uptimeSecs: number;
}

export type PluginStatus =
  "discovered" | "disabled" | "loading" | "active" | "failed" | "unloading";
export type PluginRuntime = "wasm" | "node" | "skills";
export type PluginProcessState =
  "not_applicable" | "stopped" | "starting" | "running" | "failed";
export interface PluginInfo {
  id: string;
  name: string;
  version: string;
  enabled: boolean;
  status: PluginStatus;
  tools: string[];
  error: string | null;
  description: string | null;
  author: string | null;
  runtime: PluginRuntime;
  capabilities: string[];
  permissions: string[];
  trustedCode: boolean;
  processState: PluginProcessState;
  entry: string;
  engineNode: string | null;
  trustConfirmed: boolean;
  skills: string[];
  dependencies: { command: string; available: boolean }[];
  /** First-party plugin shipped with miniQ: can be disabled, not uninstalled. */
  bundled: boolean;
  /** MCP servers (connectors) the plugin contributes while enabled. */
  mcpServers: { name: string; description: string | null }[];
}
export interface PluginListResult {
  plugins: PluginInfo[];
}

/** How risky tool calls are gated (mirrors daemon ApprovalMode). */
export type ApprovalMode = "alwaysAsk" | "restrictedAuto" | "auto" | "fullAccess";

/** Schedule spec for a recurring task. */
export type ScheduleSpec =
  | { type: "daily"; time: string }
  | { type: "weekly"; weekday: number; time: string }
  | { type: "weekdays"; weekdays: number[]; time: string }
  | { type: "interval"; minutes: number };

export type ScheduledTaskMode = "newSession" | "heartbeat";

export interface ScheduledTask {
  id: string;
  workspaceId: string;
  name: string;
  prompt: string;
  model: string;
  mode: ScheduledTaskMode;
  targetSessionId?: string | null;
  memory: string;
  schedule: ScheduleSpec;
  enabled: boolean;
  nextRunAt: string;
  lastRunAt: string | null;
  lastSessionId: string | null;
  createdAt: string;
}

export interface EventCursor {
  epoch: string;
  sequence: number;
}

export interface BrowserCapabilities {
  navigationControl: boolean;
  domSnapshot: boolean;
  elementLocators: boolean;
  screenshot: boolean;
  tabs: boolean;
  pointerInput: boolean;
  independentPointer: boolean;
  keyboardInput: boolean;
  selectInput: boolean;
}

export interface BrowserDriverRequest {
  id: string;
  sessionId: string;
  browserSessionId: string;
  operation: string;
  arguments: Record<string, unknown>;
}

export type DaemonEvent = {
  eventCursor?: EventCursor;
  payloadDeferred?: boolean;
} & (
  | {
      type: "session_approval_changed";
      sessionId: string;
      mode: ApprovalMode | null;
      /** `remote:<device>` when a remote client made the change. */
      actor?: string;
      /** Effective mode before the change. */
      previous?: ApprovalMode;
      /** True when the effective mode became more permissive. */
      raised?: boolean;
    }
  | {
      type: "model_settings_changed";
      sessionId: string;
      workspaceId: string;
      settings: import("./modelSelection").SessionModelSettings;
    }
  | {
      type: "workspace_model_settings_changed";
      workspaceId: string;
      settings: import("./modelSelection").SessionModelSettings;
    }
  | {
      type: "global_model_settings_changed";
      settings: import("./modelSelection").SessionModelSettings;
    }
  | { type: "session_status_changed"; sessionId: string; status: SessionStatus }
  | { type: "session_goal_changed"; sessionId: string; goal: SessionGoal | null }
  | { type: "turn_progress_changed"; sessionId: string; progress: TurnProgress }
  | { type: "turn_timing_changed"; sessionId: string; messageId: string; timing: TurnTiming }
  | { type: "message_created"; sessionId: string; message: Message }
  | { type: "session_restored"; sessionId: string }
  | {
      type: "session_rewritten";
      sessionId: string;
      message: Message;
      removedMessageIds: string[];
      removedToolCallIds: string[];
      removedArtifactIds: string[];
    }
  | {
      type: "assistant_delta";
      sessionId: string;
      messageId: string;
      delta: string;
    }
  | {
      type: "assistant_reasoning_delta";
      sessionId: string;
      messageId: string;
      delta: string;
    }
  | {
      type: "assistant_replaced";
      sessionId: string;
      messageId: string;
      text: string;
    }
  | {
      type: "assistant_reasoning_replaced";
      sessionId: string;
      messageId: string;
      text: string;
    }
  | {
      type: "context_compacted";
      sessionId: string;
      estimatedTokensBefore: number;
      estimatedTokensAfter: number;
    }
  | {
      type: "tool_call_started";
      sessionId: string;
      agentId?: string;
      toolCallId: string;
      toolName: string;
      input: unknown;
      createdAt?: string;
    }
  | {
      type: "tool_call_finished";
      sessionId: string;
      toolCallId: string;
      status: ToolCallStatus;
      output?: unknown;
      completedAt?: string;
    }
  | {
      type: "approval_requested";
      sessionId: string;
      approval: Approval;
      toolName: string;
      input: unknown;
      riskLevel: RiskLevel;
    }
  | { type: "approval_resolved"; sessionId: string; approval: Approval }
  | { type: "plan_updated"; sessionId: string; tasks: PlanTask[]; anchorMessageId?: string }
  | { type: "question_requested"; sessionId: string; question: Question }
  | {
      type: "question_resolved";
      sessionId: string;
      questionId: string;
      answer: string;
    }
  | { type: "artifact_created"; sessionId: string; artifact: Artifact }
  | { type: "turn_completed"; sessionId: string; summary?: TurnSummary }
  | { type: "turn_failed"; sessionId: string; error: string; summary?: TurnSummary }
  | { type: "session_deleted"; sessionId: string }
  | { type: "workspace_deleted"; workspaceId: string }
  | { type: "session_renamed"; sessionId: string; title: string }
  | { type: "workspace_renamed"; workspaceId: string; name: string }
  | { type: "workspace_updated"; workspace: Workspace }
  | { type: "session_pinned_changed"; sessionId: string; pinned: boolean }
  | { type: "session_archived_changed"; sessionId: string; archived: boolean }
  | { type: "queue_changed"; sessionId: string; queue: QueuedMessage[] }
  | { type: "browser_driver_requested"; request: BrowserDriverRequest }
  | { type: "plugins_changed"; plugins: PluginInfo[] }
  | { type: "settings_load_failed"; path: string; error: string; backupPath?: string }
);
