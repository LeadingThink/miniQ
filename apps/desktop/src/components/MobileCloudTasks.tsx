import { Clipboard, RefreshCw, X } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { MOBILE_API_BASE_URL } from "../mobileApiConfig";
import "./MobileCloudTasks.css";

export type MobileCloudTask = {
  id: string; model: string; prompt: string; runAt: number;
  status: "queued" | "running" | "succeeded" | "failed" | "cancelled";
  result: string | null; error: string | null;
};
type Props = { apiKey: string; model: string; draft?: string };
const RETRIES = 2;
const REQUEST_TIMEOUT = 15_000;
const MAX_TASKS = 10;
const MAX_ACTIVE_TASKS = 3;
const TERMINAL = new Set<MobileCloudTask["status"]>(["succeeded", "failed", "cancelled"]);
const STATUS_LABEL: Record<MobileCloudTask["status"], string> = {
  queued: "排队中", running: "执行中", succeeded: "已完成", failed: "失败", cancelled: "已取消",
};
export const mobileCloudTasksEnabled = import.meta.env.VITE_MINIQ_CLOUD_TASKS === "1";

function taskUrl(path = "") { return `${MOBILE_API_BASE_URL}/tasks${path}`; }
function utf8Length(value: string) { return new TextEncoder().encode(value).length; }
function errorText(cause: unknown) { return cause instanceof Error ? cause.message : "请求失败，请稍后重试。"; }
function localDateTimeValue(date: Date) {
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}T${pad(date.getHours())}:${pad(date.getMinutes())}`;
}
function localDateTimeEpoch(value: string) {
  const match = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2})$/.exec(value);
  if (!match) return NaN;
  const [, year, month, day, hour, minute] = match.map(Number);
  const date = new Date(year, month - 1, day, hour, minute, 0, 0);
  return date.getFullYear() === year && date.getMonth() === month - 1 && date.getDate() === day
    && date.getHours() === hour && date.getMinutes() === minute ? date.getTime() : NaN;
}
function isTask(value: unknown): value is MobileCloudTask {
  if (!value || typeof value !== "object") return false;
  const task = value as Partial<MobileCloudTask>;
  return typeof task.id === "string" && typeof task.model === "string" && typeof task.prompt === "string"
    && typeof task.runAt === "number" && typeof task.status === "string"
    && (task.result === null || typeof task.result === "string")
    && (task.error === null || typeof task.error === "string")
    && ["queued", "running", "succeeded", "failed", "cancelled"].includes(task.status);
}
function requireTask(value: unknown, message: string) {
  if (!isTask(value)) throw new Error(message);
  return value;
}

type RequestResult<T> = { body: T; etag: string | null } | null;

async function request<T>(apiKey: string, input: RequestInfo | URL, init: RequestInit = {}, acceptNotModified = false, scopeSignal?: AbortSignal): Promise<RequestResult<T>> {
  let last: unknown;
  for (let attempt = 0; attempt <= RETRIES; attempt += 1) {
    if (scopeSignal?.aborted) throw new DOMException("请求已取消", "AbortError");
    const controller = new AbortController();
    const abort = () => controller.abort();
    scopeSignal?.addEventListener("abort", abort, { once: true });
    const timer = window.setTimeout(() => controller.abort(), REQUEST_TIMEOUT);
    try {
      const response = await fetch(input, { ...init, redirect: "error", signal: controller.signal,
        headers: { Accept: "application/json", Authorization: `Bearer ${apiKey}`, ...init.headers } });
      if (acceptNotModified && response.status === 304) return null;
      const body = await response.json().catch(() => ({}));
      if (!response.ok) {
        const message = typeof body?.error === "string" ? body.error : `请求失败（${response.status}）`;
        throw new Error(message);
      }
      return { body: body as T, etag: response.headers.get("etag") };
    } catch (cause) {
      last = cause;
      if (scopeSignal?.aborted || (!(cause instanceof TypeError) && !(cause instanceof DOMException && cause.name === "AbortError"))) throw cause;
      if (attempt === RETRIES) throw new Error(errorText(cause));
    } finally { window.clearTimeout(timer); scopeSignal?.removeEventListener("abort", abort); }
  }
  throw new Error(errorText(last));
}

function formatRunAt(runAt: number) { return runAt === 0 ? "立即执行" : new Date(runAt).toLocaleString(); }
function terminalStatus(status: MobileCloudTask["status"]) { return TERMINAL.has(status); }
export function MobileCloudTasks({ apiKey, model, draft = "" }: Props) {
  const [tasks, setTasks] = useState<MobileCloudTask[]>([]);
  const [prompt, setPrompt] = useState(draft);
  const [runAt, setRunAt] = useState("0");
  const [timeError, setTimeError] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const etag = useRef<string | null>(null);
  const scope = useRef(new AbortController());
  const loading = useRef(false);
  const version = useRef(0);
  const pending = useRef<{ signature: string; id: string } | null>(null);
  const active = tasks.filter(task => !terminalStatus(task.status)).length;
  const load = useCallback(async () => {
    if (!apiKey || busy || loading.current || document.hidden) return;
    const revision = version.current;
    const signal = scope.current.signal;
    loading.current = true;
    try {
      const response = await request<{ tasks: MobileCloudTask[] }>(apiKey, taskUrl(), {
        headers: etag.current ? { "If-None-Match": etag.current } : undefined,
      }, true, signal);
      if (!response || signal.aborted || revision !== version.current) return;
      if (!Array.isArray(response.body?.tasks)) throw new Error("任务列表格式无效。");
      setTasks(response.body.tasks.map(item => requireTask(item, "任务列表格式无效。")));
      etag.current = response.etag;
      setError("");
    } catch (cause) {
      if (!signal.aborted && revision === version.current) setError(errorText(cause));
    } finally { if (!signal.aborted) loading.current = false; }
  }, [apiKey, busy]);

  useEffect(() => {
    const controller = new AbortController();
    scope.current = controller;
    loading.current = false;
    etag.current = null;
    setTasks([]);
    void load();
    return () => controller.abort();
  }, [apiKey]);
  useEffect(() => {
    const timer = active ? window.setInterval(load, 15000) : undefined;
    document.addEventListener("visibilitychange", load);
    return () => { window.clearInterval(timer); document.removeEventListener("visibilitychange", load); };
  }, [active, load]);

  const create = async () => {
    const text = prompt;
    if (!text.trim() || utf8Length(text) > 12_000 || !model || busy || active >= MAX_ACTIVE_TASKS || tasks.length >= MAX_TASKS) return;
    const selected = runAt === "0" ? 0 : localDateTimeEpoch(runAt);
    if (selected !== 0 && (!Number.isFinite(selected) || selected <= Date.now() || selected > Date.now() + 7 * 24 * 60 * 60 * 1000)) {
      setTimeError("执行时间必须是当前时间之后、7 天之内的本地时间。");
      return;
    }
    const signature = JSON.stringify([text, model, selected]);
    if (pending.current?.signature !== signature) pending.current = { signature, id: crypto.randomUUID() };
    await mutate("", { id: pending.current.id, prompt: text, model, runAt: selected });
  };
  const mutate = async (id: string, input?: object) => {
    if (busy || !apiKey) return;
    version.current++;
    const signal = scope.current.signal;
    setBusy(true); setError(""); setTimeError("");
    try {
      const response = await request<{ task: MobileCloudTask }>(apiKey, taskUrl(id ? "/" + encodeURIComponent(id) + "/cancel" : ""), {
        method: "POST", ...(input && { headers: { "Content-Type": "application/json" }, body: JSON.stringify(input) }),
      }, false, signal);
      if (signal.aborted) return;
      const next = requireTask(response?.body?.task, "任务返回格式无效。");
      setTasks(current => [next, ...current.filter(item => item.id !== next.id)]);
      etag.current = null;
      if (!id) { pending.current = null; setPrompt(""); setRunAt("0"); }
    } catch (cause) { if (!signal.aborted) setError(errorText(cause)); }
    finally { if (!signal.aborted) setBusy(false); }
  };
  const copy = async (text: string) => {
    try { await navigator.clipboard.writeText(text); }
    catch (cause) { setError(`复制失败：${errorText(cause)}`); }
  };
  const tooLong = utf8Length(prompt) > 12_000;
  return <section className="mobile-cloud-tasks" aria-label="云端任务">
    <h3>一次性文字报告</h3>
    <p>由 <strong>{model || "当前模型"}</strong> 按用量计费。只使用下方文字，不联网。任务结束后保留 7 天。</p>
    <p>当前 API Key 由服务端加密暂存，任务结束或取消时清除。</p>
    <textarea aria-label="任务提示词" rows={3} disabled={busy} value={prompt} maxLength={12000} onChange={event => setPrompt(event.target.value)} placeholder="写下要生成的报告要求…" />
    <label>执行时间<select disabled={busy} aria-label="执行时间" value={runAt === "0" ? "0" : "custom"} onChange={event => {
      setRunAt(event.target.value === "0" ? "0" : localDateTimeValue(new Date(Date.now() + 3600000))); setTimeError("");
    }}><option value="0">立即执行</option><option value="custom">指定时间（7 天内）</option></select></label>
    {runAt !== "0" && <input disabled={busy} aria-label="本地时间" type="datetime-local" value={runAt} onChange={event => { setRunAt(event.target.value); setTimeError(""); }} />}
    {(active >= MAX_ACTIVE_TASKS || tasks.length >= MAX_TASKS) && <p>最多同时处理 3 个任务，最多保留 10 条记录。</p>}
    {timeError && <p role="alert">{timeError}</p>}
    {tooLong && <p role="alert">提示词最多 12000 个 UTF-8 字节。</p>}
    <button type="button" className="library-primary" disabled={!apiKey || busy || tooLong || !prompt.trim() || !model || active >= MAX_ACTIVE_TASKS || tasks.length >= MAX_TASKS} onClick={() => void create()}>创建报告</button>
    {!apiKey && <p role="status">请先在设置中保存 API Key。</p>}
    {error && <p role="alert">{error}</p>}
    <button type="button" className="mobile-cloud-tasks-refresh" onClick={() => void load()}><RefreshCw size={14} />刷新任务</button>
    <div className="mobile-cloud-task-list">{tasks.map(task => <article key={task.id} className="mobile-cloud-task">
      <header><strong>{task.model}</strong><span>{STATUS_LABEL[task.status]}</span></header><p>{formatRunAt(task.runAt)}</p>
      <p className="mobile-cloud-task-prompt">任务：{task.prompt}</p>
      {task.error && <p role="alert">{task.error}</p>}
      {task.result && <><pre>{task.result}</pre><button type="button" onClick={() => void copy(task.result!)}><Clipboard size={14} />复制完整结果</button></>}
      {!terminalStatus(task.status) && <button type="button" disabled={busy} onClick={() => void mutate(task.id)}><X size={14} />取消任务</button>}
    </article>)}</div>
  </section>;
}
