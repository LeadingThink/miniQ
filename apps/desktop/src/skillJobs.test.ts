// @vitest-environment jsdom
import { afterEach, expect, it, vi } from "vitest";
import type { RpcClient } from "./rpc";
import { bounded, JobTimeout, waitForSkillJob } from "./skillJobs";

afterEach(() => vi.useRealTimers());

it("keeps polling one job and preserves its complete result", async () => {
  vi.useFakeTimers();
  const result = { content: "完整的多行技能。\n".repeat(10_000), validation: { valid: true } };
  const call = vi.fn()
    .mockResolvedValueOnce({ id: "job-a", state: "running" })
    .mockResolvedValueOnce({ id: "job-a", state: "completed", result });
  const signal = new AbortController().signal;
  const pending = waitForSkillJob({ call } as unknown as RpcClient, { jobId: "job-a", sessionId: "session-a" }, Date.now() + 10_000, signal);
  await vi.advanceTimersByTimeAsync(1000);
  expect(await pending).toBe(result);
  expect(call).toHaveBeenCalledTimes(2);
  expect(call).toHaveBeenNthCalledWith(2, "skill.job.get", { jobId: "job-a", sessionId: "session-a" }, { signal });
});

it("bounds a non-settling request and releases the deadline timer after abort", async () => {
  vi.useFakeTimers();
  const controller = new AbortController();
  const pending = bounded(new Promise(() => {}), Date.now() + 1000, controller.signal);
  const rejected = expect(pending).rejects.toBeInstanceOf(JobTimeout);
  await vi.advanceTimersByTimeAsync(1000);
  await rejected;
  const aborted = bounded(new Promise(() => {}), Date.now() + 1000, controller.signal);
  const stopped = expect(aborted).rejects.toThrow("任务已停止等待");
  controller.abort();
  await stopped;
  expect(vi.getTimerCount()).toBe(0);
});
