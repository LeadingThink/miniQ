// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { MobileCloudTasks } from "./MobileCloudTasks";

const task = (patch: Partial<Record<string, unknown>> = {}) => ({
  id: "task-1", model: "model-a", prompt: "报告", runAt: 0, status: "queued", result: null, error: null, ...patch,
});

beforeEach(() => { vi.stubGlobal("fetch", vi.fn()); vi.stubGlobal("crypto", { randomUUID: vi.fn(() => "fixed-id") }); });
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

it("prefills a draft and creates an idempotent task with the current model and key", async () => {
  const fetcher = vi.mocked(fetch);
  fetcher.mockResolvedValueOnce(new Response(JSON.stringify({ tasks: [] }), { status: 200 }))
    .mockResolvedValueOnce(new Response(JSON.stringify({ task: task({ status: "running" }) }), { status: 200 }));
  render(<MobileCloudTasks apiKey="key-a" model="model-a" draft="草稿内容" />);
  expect((screen.getByRole("textbox", { name: "任务提示词" }) as HTMLTextAreaElement).value).toBe("草稿内容");
  fireEvent.click(screen.getByRole("button", { name: "创建报告" }));
  await waitFor(() => expect(fetcher).toHaveBeenCalledTimes(2));
  const [, init] = fetcher.mock.calls[1]!;
  expect(init?.redirect).toBe("error");
  expect(init?.headers).toMatchObject({ Authorization: "Bearer key-a", "Content-Type": "application/json" });
  expect(JSON.parse(String(init?.body))).toEqual({ id: "fixed-id", prompt: "草稿内容", model: "model-a", runAt: 0 });
  expect(screen.getByText(/当前 API Key 由服务端加密暂存/)).toBeTruthy();
});

it("retries a transient create failure with the same id and renders the terminal result", async () => {
  const fetcher = vi.mocked(fetch);
  fetcher.mockResolvedValueOnce(new Response(JSON.stringify({ tasks: [] }), { status: 200 }))
    .mockRejectedValueOnce(new TypeError("网络暂时不可用"))
    .mockResolvedValueOnce(new Response(JSON.stringify({ task: task({ status: "succeeded", result: "完整报告" }) }), { status: 200 }));
  render(<MobileCloudTasks apiKey="key-a" model="model-a" draft="报告" />);
  fireEvent.click(screen.getByRole("button", { name: "创建报告" }));
  await screen.findByText("完整报告");
  expect(fetcher).toHaveBeenCalledTimes(3);
  expect(JSON.parse(String(fetcher.mock.calls[1]?.[1]?.body)).id).toBe(JSON.parse(String(fetcher.mock.calls[2]?.[1]?.body)).id);
  expect(screen.queryByRole("status")).toBeNull();
});

it("cancels a task and sends no request body", async () => {
  const fetcher = vi.mocked(fetch);
  fetcher.mockResolvedValueOnce(new Response(JSON.stringify({ tasks: [task({ status: "running" })] }), { status: 200 }))
    .mockResolvedValueOnce(new Response(JSON.stringify({ task: task({ status: "cancelled" }) }), { status: 200 }));
  render(<MobileCloudTasks apiKey="key-a" model="model-a" />);
  await screen.findByText("执行中");
  fireEvent.click(screen.getByRole("button", { name: "取消任务" }));
  await screen.findByText("已取消");
  expect(fetcher.mock.calls[1]?.[0]).toContain("/tasks/task-1/cancel");
  expect(fetcher.mock.calls[1]?.[1]?.body).toBeUndefined();
});

it("uses ETag on refresh and keeps the previous list on 304", async () => {
  const fetcher = vi.mocked(fetch);
  fetcher.mockResolvedValueOnce(new Response(JSON.stringify({ tasks: [task({ id: "first" })] }), { status: 200, headers: { etag: '"v1"' } }))
    .mockResolvedValueOnce(new Response(null, { status: 304 }));
  render(<MobileCloudTasks apiKey="key-a" model="model-a" />);
  await screen.findByText("排队中");
  fireEvent.click(screen.getByRole("button", { name: "刷新任务" }));
  await waitFor(() => expect(fetcher).toHaveBeenCalledTimes(2));
  expect(fetcher.mock.calls[1]?.[1]?.headers).toMatchObject({ "If-None-Match": '"v1"' });
  expect(screen.getByText("排队中")).toBeTruthy();
});

it("keeps at most ten tasks and prevents a fourth active task", async () => {
  const fetcher = vi.mocked(fetch);
  const tasks = Array.from({ length: 10 }, (_, index) => task({ id: `task-${index}`, status: index < 3 ? "running" : "succeeded" }));
  fetcher.mockResolvedValueOnce(new Response(JSON.stringify({ tasks }), { status: 200 }));
  render(<MobileCloudTasks apiKey="key-a" model="model-a" draft="新报告" />);
  await screen.findAllByText("执行中");
  expect(document.querySelectorAll(".mobile-cloud-task").length).toBe(10);
  expect((screen.getByRole("button", { name: "创建报告" }) as HTMLButtonElement).disabled).toBe(true);
  expect(fetcher).toHaveBeenCalledTimes(1);
});

it("keeps the complete server-constrained result for display", async () => {
  const fetcher = vi.mocked(fetch);
  const completeResult = "字".repeat(5000);
  fetcher.mockResolvedValueOnce(new Response(JSON.stringify({ tasks: [task({ status: "succeeded", result: "字".repeat(5000) })] }), { status: 200 }));
  render(<MobileCloudTasks apiKey="key-a" model="model-a" />);
  const result = await screen.findByText(completeResult);
  expect(result.textContent).toBe(completeResult);
});

it("rejects prompts over 12000 UTF-8 bytes before posting", async () => {
  const fetcher = vi.mocked(fetch);
  fetcher.mockResolvedValue(new Response(JSON.stringify({ tasks: [] }), { status: 200 }));
  render(<MobileCloudTasks apiKey="key-a" model="model-a" draft={"中".repeat(6001)} />);
  expect((await screen.findByRole("alert")).textContent).toContain("12000");
  expect((screen.getByRole("button", { name: "创建报告" }) as HTMLButtonElement).disabled).toBe(true);
  expect(fetcher).toHaveBeenCalledTimes(1);
});

it("rejects an invalid or expired local datetime and disables creation without a key", async () => {
  const fetcher = vi.mocked(fetch);
  fetcher.mockResolvedValue(new Response(JSON.stringify({ tasks: [] }), { status: 200 }));
  const view = render(<MobileCloudTasks apiKey="" model="model-a" draft="报告" />);
  expect((screen.getByRole("button", { name: "创建报告" }) as HTMLButtonElement).disabled).toBe(true);
  view.rerender(<MobileCloudTasks apiKey="key-a" model="model-a" draft="报告" />);
  fireEvent.change(screen.getByRole("combobox", { name: "执行时间" }), { target: { value: "custom" } });
  fireEvent.change(screen.getByLabelText("本地时间"), { target: { value: "2020-01-01T00:00" } });
  fireEvent.click(screen.getByRole("button", { name: "创建报告" }));
  expect((await screen.findByRole("alert")).textContent).toContain("7 天");
  expect(fetcher.mock.calls.length).toBeGreaterThanOrEqual(1);
});
