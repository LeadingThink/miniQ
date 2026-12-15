import {
  Check,
  ChevronRight,
  CircleDot,
  CircleSlash,
  CircleX,
  LoaderCircle,
  RotateCcw,
  RefreshCw,
} from "lucide-react";
import { useEffect, useId, useState } from "react";
import type { PlanTask, ToolCall, TurnProgress } from "../types";
import { ToolPayload } from "./ToolPayload";
import { ComputerObservation } from "./ComputerObservation";
import type { RpcClient } from "../rpc";
import { formatDuration } from "../time";
import { LiveElapsed } from "./LiveElapsed";
import { useToolDetail } from "../hooks/useToolDetail";
import { ToolSemanticView } from "./ToolSemanticView";
import { toolStepTitle } from "./toolSummary";
import {
  automationActionLabel,
  automationInputSummary,
  automationResultLabel,
  isAutomationCall,
} from "./automationActivity";

interface ToolAction {
  running: string;
  finished: string;
}

const TOOL_ACTIONS: Record<string, ToolAction> = {
  file_read: { running: "正在读取文件", finished: "读取了文件" },
  view_image: { running: "正在查看图片", finished: "查看了图片" },
  view_pdf: { running: "正在查看 PDF 页面", finished: "查看了 PDF 页面" },
  view_video: { running: "正在查看视频画面", finished: "查看了视频画面" },
  transcribe_audio: { running: "正在转写音视频语音", finished: "转写了音视频语音" },
  file_list: { running: "正在查看目录", finished: "查看了目录" },
  file_glob: { running: "正在查找文件", finished: "查找了文件" },
  file_grep: { running: "正在搜索代码", finished: "搜索了代码" },
  file_write: { running: "正在创建文件", finished: "创建了文件" },
  file_edit: { running: "正在修改文件", finished: "修改了文件" },
  file_patch: { running: "正在应用代码补丁", finished: "应用了代码补丁" },
  process_input: { running: "正在向终端输入", finished: "已向终端输入" },
  process_output: { running: "正在读取进程输出", finished: "读取了进程输出" },
  process_resize: { running: "正在调整终端尺寸", finished: "调整了终端尺寸" },
  agent_result: { running: "正在读取子任务结果", finished: "读取了子任务结果" },
  agent_wait: { running: "正在等待子任务", finished: "已检查子任务状态" },
  shell_run: { running: "正在运行命令", finished: "运行了命令" },
  shell_batch: { running: "正在运行命令", finished: "运行了命令" },
  apply_patch: { running: "正在应用代码补丁", finished: "应用了代码补丁" },
  git_status: { running: "正在检查 Git 状态", finished: "检查了 Git 状态" },
  git_diff: { running: "正在查看代码改动", finished: "查看了代码改动" },
  web_search: { running: "正在搜索网页", finished: "搜索了网页" },
  web_fetch: { running: "正在读取网页", finished: "读取了网页" },
  http_request: { running: "正在请求接口", finished: "请求了接口" },
  browser_automation: { running: "正在操作浏览器", finished: "操作了浏览器" },
  computer_use: { running: "正在操作桌面", finished: "操作了桌面" },
  app_automation: { running: "正在后台操作应用", finished: "后台应用操作" },
  doc_read: { running: "正在读取文档", finished: "读取了文档" },
  doc_write: { running: "正在生成文档", finished: "生成了文档" },
  memory_search: { running: "正在检索记忆", finished: "检索了记忆" },
  memory_write: { running: "正在保存记忆", finished: "保存了记忆" },
  memory_read: { running: "正在读取记忆", finished: "读取了记忆" },
  memory_project_read: { running: "正在读取项目进展", finished: "读取了项目进展" },
  memory_forget: { running: "正在删除记忆", finished: "删除了记忆" },
  skill_read: { running: "正在加载技能", finished: "加载了技能" },
  ask_user: { running: "正在准备确认问题", finished: "确认了下一步" },
};

export function toolActionLabel(toolName: string, running: boolean, input?: unknown): string {
  const automation = automationActionLabel(toolName, input, running);
  if (automation) return automation;
  const action = TOOL_ACTIONS[toolName];
  if (action) return running ? action.running : action.finished;
  return running ? `正在执行 ${toolName}` : `已执行 ${toolName}`;
}

/** One-line human summary of the most relevant tool input. */
export function toolInputSummary(call: ToolCall): string {
  const automation = automationInputSummary(call);
  if (automation) return automation;
  const input = (call.input ?? {}) as Record<string, unknown>;
  const keys = [
    "path",
    "command",
    "url",
    "query",
    "pattern",
    "name",
    "prompt",
    "action",
  ];
  for (const key of keys) {
    if (typeof input[key] === "string") return input[key];
  }
  return "";
}

export function toolDuration(call: ToolCall): string | null {
  if (!call.completedAt) return null;
  const elapsed =
    new Date(call.completedAt).getTime() - new Date(call.createdAt).getTime();
  return formatDuration(elapsed);
}

function statusText(call: ToolCall): string | null {
  switch (call.status) {
    case "waiting_approval":
      return "等待确认";
    case "failed":
      return "失败";
    case "rejected":
      return "已拒绝";
    case "cancelled":
      return "已取消";
    default:
      return null;
  }
}

export function ToolStep(props: {
  client?: RpcClient;
  call: ToolCall;
  onRollback?: (checkpointId: string) => void;
  defaultExpanded?: boolean;
}) {
  const [open, setOpen] = useState(props.defaultExpanded === true);
  const [rawOpen, setRawOpen] = useState(false);
  const detailId = useId();
  useEffect(() => {
    if (props.defaultExpanded) setOpen(true);
  }, [props.defaultExpanded]);
  const detail = useToolDetail(props.client, props.call, open);
  const { call } = detail;
  const running =
    call.status === "running" || call.status === "waiting_approval";
  const checkpointId =
    call.output && typeof call.output === "object"
      ? ((call.output as Record<string, unknown>).checkpointId as
          string | undefined)
      : undefined;
  const summary = toolInputSummary(call);
  const title = toolStepTitle(call, running);
  const headSummary = title ? title.target : summary;
  const duration = toolDuration(call);
  const state = statusText(call);
  const automation = isAutomationCall(call);
  const resultLabel = automationResultLabel(call);

  return (
    <div
      className={`tool-step ${call.status}`}
      aria-live={running ? "polite" : undefined}
    >
      <div className="tool-step-head">
        <button
          type="button"
          className="tool-step-toggle"
          aria-expanded={open}
          aria-controls={detailId}
          onClick={() => setOpen((value) => !value)}
        >
          <span className="tool-step-marker" aria-hidden="true">
            {running ? (
              <CircleDot size={15} />
            ) : call.status === "succeeded" ? (
              <Check size={14} />
            ) : call.status === "failed" ? (
              <CircleX size={14} />
            ) : (
              <CircleSlash size={14} />
            )}
          </span>
          <span className="tool-action">
            {title ? title.verb : toolActionLabel(call.toolName, running, call.input)}
          </span>
          {headSummary && (
            <span className="tool-summary" title={headSummary}>
              {headSummary}
            </span>
          )}
          {state && (
            <span className={`tool-step-state ${call.status}`}>{state}</span>
          )}
          {running ? (
            <LiveElapsed startedAt={call.createdAt} className="tool-duration" />
          ) : (
            duration && <span className="tool-duration">{duration}</span>
          )}
          <ChevronRight className={`chevron ${open ? "open" : ""}`} size={14} />
        </button>
        {checkpointId && props.onRollback && call.status === "succeeded" && (
          <button
            type="button"
            className="ghost tool-rollback"
            title="回滚这一步"
            onClick={() => props.onRollback?.(checkpointId)}
          >
            <RotateCcw size={12} />
            回滚
          </button>
        )}
      </div>
      {open && (
        <div
          className="tool-step-body"
          id={detailId}
          role="region"
          aria-label={`${call.toolName} 执行详情`}
        >
          <code className="tool-identity">{call.toolName}</code>
          {call.agentId && (
            <span className="tool-identity">子任务 {call.agentId}</span>
          )}
          {detail.loading && (
            <div role="status">
              <LoaderCircle className="activity-spinner" size={14} />{" "}
              正在读取详情
            </div>
          )}
          {detail.error && (
            <div role="alert">
              {detail.error}
              <button
                type="button"
                className="icon-button"
                title="重试读取详情"
                aria-label="重试读取详情"
                onClick={detail.retry}
              >
                <RefreshCw size={14} />
              </button>
            </div>
          )}
          {!call.payloadDeferred && (
            <>
              {automation && (
                <div className="automation-step-summary">
                  <strong>{toolActionLabel(call.toolName, running, call.input)}</strong>
                  {summary && <span>{summary}</span>}
                  {resultLabel && <small>{resultLabel}</small>}
                </div>
              )}
              {props.client && (
                <ComputerObservation call={call} client={props.client} />
              )}
              <ToolSemanticView call={call} />
              <button
                type="button"
                className="tool-raw-toggle"
                aria-expanded={rawOpen}
                onClick={() => setRawOpen((value) => !value)}
              >
                {rawOpen ? "收起详情" : "查看详情"}
              </button>
              {rawOpen && (
                <>
                  <ToolPayload label="输入" value={call.input} />
                  {call.output !== undefined && call.output !== null && (
                    <ToolPayload label="结果" value={call.output} />
                  )}
                </>
              )}
            </>
          )}
        </div>
      )}
    </div>
  );
}

export function planCounts(plan: PlanTask[]) {
  const done = plan.filter((task) => task.status === "completed").length;
  return { done, total: plan.length };
}

/** The current task step: the first in-progress task, else the
 * first unfinished task, else the last task. Returns a 1-based index. */
export function currentPlanStep(plan: PlanTask[]): number {
  const active = plan.findIndex((task) => task.status === "in_progress");
  if (active >= 0) return active + 1;
  const pending = plan.findIndex((task) => task.status !== "completed");
  if (pending >= 0) return pending + 1;
  return plan.length;
}

export function PlanSteps({ plan, busy }: { plan: PlanTask[]; busy: boolean }) {
  return (
    <ol>
      {plan.map((task, index) => (
        <li
          key={`${index}-${task.content}`}
          className={!busy && task.status === "in_progress" ? "pending" : task.status}
        >
          <span className="plan-step-marker" aria-hidden="true">
            {task.status === "completed" ? (
              <Check size={12} />
            ) : task.status === "in_progress" && busy ? (
              <CircleDot size={13} />
            ) : (
              <span />
            )}
          </span>
          <span>{task.content}</span>
        </li>
      ))}
    </ol>
  );
}

/** A turn's plan inside the timeline: one collapsed line that expands to the steps. */
export function TurnPlanSummary({ plan, busy = false }: { plan: PlanTask[]; busy?: boolean }) {
  const [open, setOpen] = useState(false);
  const listId = useId();
  if (plan.length === 0) return null;
  const { done, total } = planCounts(plan);
  return (
    <section className={`turn-plan${open ? " open" : ""}`} aria-label={`任务步骤 ${done}/${total}`}>
      <button
        type="button"
        className="turn-plan-toggle"
        aria-expanded={open}
        aria-controls={listId}
        onClick={() => setOpen((value) => !value)}
      >
        <ChevronRight size={14} className="turn-plan-chevron" aria-hidden="true" />
        <span>共 {total} 个任务，已完成 {done} 个</span>
      </button>
      {open && (
        <div id={listId} className="turn-plan-list execution-plan">
          <PlanSteps plan={plan} busy={busy} />
        </div>
      )}
    </section>
  );
}

export function PlanProgress({
  plan,
  busy,
}: {
  plan: PlanTask[];
  busy: boolean;
}) {
  if (plan.length === 0) return null;
  const done = plan.filter((task) => task.status === "completed").length;

  return (
    <section
      className="execution-plan"
      aria-label={`任务进度 ${done}/${plan.length}`}
    >
      <div className="execution-plan-head">
        <strong>
          {done === plan.length
            ? "任务步骤已完成"
            : busy
              ? "任务进度"
              : "本轮已结束，步骤待核对"}
        </strong>
        <span>
          {done}/{plan.length}
          {!busy && done < plan.length ? " 已确认" : ""}
        </span>
      </div>
      <progress value={done} max={plan.length} aria-label="已完成任务步骤" />
      <PlanSteps plan={plan} busy={busy} />
    </section>
  );
}

export function turnProgressLabel(progress: TurnProgress | null): string {
  if (!progress) return "正在分析并准备下一步";
  if (progress.retry) {
    const prefix = `${progress.retry.reason ?? "模型请求暂时失败"}，`;
    return progress.phase === "waiting_retry"
      ? `${prefix}等待自动重试（第 ${progress.retry.attempt} 次）`
      : `${prefix}正在第 ${progress.retry.attempt} 次重试`;
  }
  switch (progress.phase) {
    case "preparing_context":
      return "正在读取会话和工作区";
    case "compacting_context":
      return "正在整理较长的会话上下文";
    case "requesting_model":
      return progress.modelStep === 1
        ? "正在请求模型分析任务"
        : "正在将执行结果交给模型";
    case "receiving_model":
      return "模型正在生成响应";
    case "waiting_retry":
      return "模型请求暂时失败，等待自动重试";
    case "finalizing":
      return "正在核对任务步骤并保存结果";
  }
}
