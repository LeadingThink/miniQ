import type { RpcClient } from "./rpc";
import { throwIfAborted } from "./abortSignal";

export interface SkillJob<T> {
  id: string;
  state: "running" | "completed" | "failed" | "cancelled";
  result?: T;
  error?: string;
}

export class JobTimeout extends Error {}
export class JobFailed extends Error {}

// Bound every RPC, including transports that do not settle after cancellation.
export function bounded<T>(promise: Promise<T>, deadline: number, signal: AbortSignal): Promise<T> {
  return new Promise((resolve, reject) => {
    let settled = false;
    const abort = () => finish(() => reject(new Error("任务已停止等待")));
    const timer = window.setTimeout(() => finish(() => reject(new JobTimeout("等待已超时；任务可能仍在后台运行，请检查状态或取消任务。"))), Math.max(0, deadline - Date.now()));
    function finish(action: () => void) {
      if (settled) return;
      settled = true;
      window.clearTimeout(timer);
      signal.removeEventListener("abort", abort);
      action();
    }
    signal.addEventListener("abort", abort, { once: true });
    if (signal.aborted) abort();
    promise.then(value => finish(() => resolve(value)), error => finish(() => reject(error)));
  });
}

/** Read the completed result rather than treating a job receipt as a draft. */
export async function waitForSkillJob<T>(
  client: RpcClient,
  params: { jobId: string; sessionId?: string },
  deadline: number,
  signal: AbortSignal,
): Promise<T> {
  while (true) {
    throwIfAborted(signal);
    const job = await bounded(client.call<SkillJob<T>>("skill.job.get", params, { signal }), deadline, signal);
    if (job.state === "completed") {
      if (job.result == null) throw new JobFailed("任务未返回技能草稿，请重试。");
      return job.result;
    }
    if (job.state === "failed" || job.state === "cancelled") {
      throw new JobFailed(job.error ?? "技能草稿任务已取消");
    }
    await bounded(new Promise<void>(resolve => window.setTimeout(resolve, 1000)), deadline, signal);
  }
}
