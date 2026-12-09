// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { RpcClient } from "../rpc";
import { CreateSkillDialog } from "./CreateSkillDialog";

afterEach(() => { cleanup(); vi.useRealTimers(); });
const content = "---\nname: weekly-report\ndescription: 汇总本周提交生成周报\n---\n\n## 步骤\n1. 读取 git log\n";
const ok = { valid: true, name: "weekly-report", existingSkill: false, checks: [{ id: "format", level: "ok", message: "格式与名称有效" }] };

it("generates a draft from a goal, re-validates edits and saves only valid content", async () => {
  const call = vi.fn(async (method: string, params?: { content?: string }) => {
    if (method === "skill.create") return { id: "create-1", state: "running" };
    if (method === "skill.job.get") return { id: "create-1", state: "completed", result: { content, name: "weekly-report", description: "d", validation: ok } };
    if (method === "skill.validate") return params?.content?.includes("sk-") ? { ...ok, valid: false, checks: [{ id: "secrets", level: "error", message: "疑似敏感内容" }] } : ok;
    if (method === "skill.save") return { name: "weekly-report" };
    throw new Error(method);
  });
  const onSaved = vi.fn();
  render(<CreateSkillDialog client={{ call } as unknown as RpcClient} onClose={() => {}} onSaved={onSaved} />);
  const generate = screen.getByRole("button", { name: "生成草稿" }) as HTMLButtonElement;
  expect(generate.disabled).toBe(true);
  fireEvent.change(screen.getByLabelText("这个技能要做什么？"), { target: { value: "每周五整理周报" } });
  fireEvent.click(generate);
  const editor = await screen.findByLabelText("技能内容（SKILL.md）");
  expect(call).toHaveBeenCalledWith("skill.create", { goal: "每周五整理周报" }, { signal: expect.any(AbortSignal) });
  expect((editor as HTMLTextAreaElement).value).toBe(content);
  fireEvent.change(editor, { target: { value: `${content}\napi_key=sk-abcdefghijklmnopqrst` } });
  expect((screen.getByRole("button", { name: "保存技能" }) as HTMLButtonElement).disabled).toBe(true);
  expect(await screen.findByText("疑似敏感内容")).toBeTruthy();
  fireEvent.change(editor, { target: { value: content } });
  await waitFor(() => expect((screen.getByRole("button", { name: "保存技能" }) as HTMLButtonElement).disabled).toBe(false));
  fireEvent.click(screen.getByRole("button", { name: "保存技能" }));
  await waitFor(() => expect(onSaved).toHaveBeenCalledWith("weekly-report"));
  expect(call).toHaveBeenCalledWith("skill.save", { content });
});

it("keeps the description and shows the error when generation fails", async () => {
  const call = vi.fn(async () => { throw new Error("模型服务不可用"); });
  render(<CreateSkillDialog client={{ call } as unknown as RpcClient} onClose={() => {}} onSaved={() => {}} />);
  fireEvent.change(screen.getByLabelText("这个技能要做什么？"), { target: { value: "检查依赖更新" } });
  fireEvent.click(screen.getByRole("button", { name: "生成草稿" }));
  expect((await screen.findByRole("alert")).textContent).toContain("模型服务不可用");
  expect((screen.getByLabelText("这个技能要做什么？") as HTMLTextAreaElement).value).toBe("检查依赖更新");
});

it("waits through running jobs before showing or validating the generated draft", async () => {
  vi.useFakeTimers();
  let polls = 0;
  const call = vi.fn(async (method: string) => {
    if (method === "skill.create") return { id: "create-1", state: "running" };
    if (method === "skill.job.get") return ++polls === 1
      ? { id: "create-1", state: "running" }
      : { id: "create-1", state: "completed", result: { content, validation: ok } };
    if (method === "skill.validate") return ok;
    throw new Error(method);
  });
  render(<CreateSkillDialog client={{ call } as unknown as RpcClient} onClose={() => {}} onSaved={() => {}} />);
  fireEvent.change(screen.getByLabelText("这个技能要做什么？"), { target: { value: "每周五整理周报" } });
  fireEvent.click(screen.getByRole("button", { name: "生成草稿" }));
  await act(async () => {});
  expect(screen.getByRole<HTMLButtonElement>("button", { name: "正在生成…" }).disabled).toBe(true);
  expect(screen.queryByLabelText("技能内容（SKILL.md）")).toBeNull();
  expect(call.mock.calls.some(([method]) => method === "skill.validate")).toBe(false);
  await act(async () => { await vi.advanceTimersByTimeAsync(1000); });
  expect(screen.getByRole<HTMLTextAreaElement>("textbox", { name: "技能内容（SKILL.md）" }).value).toBe(content);
  expect(polls).toBe(2);
  expect(call.mock.calls.filter(([method]) => method === "skill.create")).toHaveLength(1);
});

it.each(["failed", "cancelled"])("keeps the goal available when the generation job is %s", async (state) => {
  const call = vi.fn(async (method: string) => method === "skill.create"
    ? { id: "create-1", state: "running" }
    : { id: "create-1", state, error: "技能生成未完成" });
  render(<CreateSkillDialog client={{ call } as unknown as RpcClient} onClose={() => {}} onSaved={() => {}} />);
  fireEvent.change(screen.getByLabelText("这个技能要做什么？"), { target: { value: "检查依赖更新" } });
  fireEvent.click(screen.getByRole("button", { name: "生成草稿" }));
  expect((await screen.findByRole("alert")).textContent).toContain("技能生成未完成");
  expect(screen.getByRole<HTMLTextAreaElement>("textbox", { name: "这个技能要做什么？" }).value).toBe("检查依赖更新");
  expect(screen.queryByLabelText("技能内容（SKILL.md）")).toBeNull();
});

it.each([undefined, { validation: ok }, { content: "", validation: ok }])(
  "rejects a completed job without a usable draft: %j", async (result) => {
    const call = vi.fn(async (method: string) => method === "skill.create"
      ? { id: "create-1", state: "running" }
      : { id: "create-1", state: "completed", result });
    render(<CreateSkillDialog client={{ call } as unknown as RpcClient} onClose={() => {}} onSaved={() => {}} />);
    fireEvent.change(screen.getByLabelText("这个技能要做什么？"), { target: { value: "检查依赖更新" } });
    fireEvent.click(screen.getByRole("button", { name: "生成草稿" }));
    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(screen.queryByLabelText("技能内容（SKILL.md）")).toBeNull();
    expect(call.mock.calls.some(([method]) => method === "skill.validate")).toBe(false);
  },
);

it("ignores stale validation results and blocks saving until the current edit is checked", async () => {
  vi.useFakeTimers();
  let resolveOld!: (value: typeof ok) => void;
  let rejectCurrent!: (error: Error) => void;
  const call = vi.fn(async (method: string, params?: { content?: string }) => {
    if (method === "skill.create") return { id: "create-1", state: "running" };
    if (method === "skill.job.get") return { id: "create-1", state: "completed", result: { content, validation: ok } };
    if (method === "skill.validate") {
      if (params?.content === content) return new Promise<typeof ok>((resolve) => { resolveOld = resolve; });
      return new Promise<typeof ok>((_resolve, reject) => { rejectCurrent = reject; });
    }
    throw new Error(method);
  });
  render(<CreateSkillDialog client={{ call } as unknown as RpcClient} onClose={() => {}} onSaved={() => {}} />);
  fireEvent.change(screen.getByLabelText("这个技能要做什么？"), { target: { value: "每周五整理周报" } });
  fireEvent.click(screen.getByRole("button", { name: "生成草稿" }));
  await act(async () => {});
  await act(async () => { await vi.advanceTimersByTimeAsync(300); });
  fireEvent.change(screen.getByLabelText("技能内容（SKILL.md）"), { target: { value: "还不是技能文件" } });
  const save = screen.getByRole<HTMLButtonElement>("button", { name: "保存技能" });
  expect(save.disabled).toBe(true);
  await act(async () => { resolveOld(ok); await vi.advanceTimersByTimeAsync(300); });
  expect(save.disabled).toBe(true);
  await act(async () => { rejectCurrent(new Error("校验服务不可用")); });
  expect(screen.getByRole("alert").textContent).toContain("校验服务不可用");
  expect(save.disabled).toBe(true);
  fireEvent.click(save);
  expect(call.mock.calls.some(([method]) => method === "skill.save")).toBe(false);
});

it("stops polling when the dialog is unmounted and ignores the late draft", async () => {
  vi.useFakeTimers();
  let resolveStatus!: (value: unknown) => void;
  const call = vi.fn(async (method: string, _params?: unknown, _options?: { signal: AbortSignal }) => method === "skill.create"
    ? { id: "create-1", state: "running" }
    : new Promise((resolve) => { resolveStatus = resolve; }));
  const panel = render(<CreateSkillDialog client={{ call } as unknown as RpcClient} onClose={() => {}} onSaved={() => {}} />);
  fireEvent.change(screen.getByLabelText("这个技能要做什么？"), { target: { value: "每周五整理周报" } });
  fireEvent.click(screen.getByRole("button", { name: "生成草稿" }));
  await act(async () => {});
  const options = call.mock.calls.find(([method]) => method === "skill.job.get")?.[2] as { signal: AbortSignal };
  panel.unmount();
  expect(options.signal.aborted).toBe(true);
  await act(async () => {
    resolveStatus({ id: "create-1", state: "completed", result: { content, validation: ok } });
    await vi.advanceTimersByTimeAsync(1000);
  });
  expect(call.mock.calls.filter(([method]) => method === "skill.job.get")).toHaveLength(1);
  expect(call.mock.calls.some(([method]) => method === "skill.validate" || method === "skill.save")).toBe(false);
});
