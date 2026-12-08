// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { RpcClient } from "../rpc";
import { ProjectInstructions } from "./ProjectInstructions";

const preview = "# 项目规范\n\n" + "保留完整内容，包括空格、中文和代码。\n".repeat(60);
const view = {
  workspaceId: "project", workspacePath: "D:/study/medlingo",
  settings: { enabled: true, filenames: ["AGENTS.override.md", "AGENTS.md"], maxBytes: 32768, projectRootMarkers: [".git"] },
  files: [
    { path: "D:/study/medlingo/AGENTS.md", bytes: 25438, renderedBytes: 25436, truncated: false },
    { path: "D:/study/medlingo/嵌套目录/更深一级的完整目录名称/AGENTS.md", bytes: 123, renderedBytes: 123, truncated: false },
  ],
  totalBytes: 25559, preview, truncated: false,
};

afterEach(cleanup);

it("keeps all instruction content, paths and metadata in the styled page", async () => {
  const call = vi.fn().mockResolvedValue(view);
  const { container } = render(<ProjectInstructions client={{ call } as unknown as RpcClient} workspaceId="project" />);
  const editor = screen.getByRole<HTMLTextAreaElement>("textbox", { name: /编辑 AGENTS.md/ });
  await waitFor(() => expect(editor.value).toBe(preview));
  expect(call).toHaveBeenCalledWith("instructions.get", { workspaceId: "project" });
  expect(screen.getByText(view.workspacePath).title).toBe(view.workspacePath);
  expect(screen.getByText("25559 / 32768 字节")).toBeTruthy();
  expect(screen.getByText("2 个")).toBeTruthy();
  for (const file of view.files) expect(screen.getByText(file.path).title).toBe(file.path);
  expect(container.querySelector(".project-instructions")).toBeTruthy();
  expect(container.querySelector(".instructions-editor")).toBeTruthy();
  expect(editor.getAttribute("aria-describedby")).toBe("instructions-editor-hint");
  expect(screen.getByRole<HTMLButtonElement>("button", { name: "保存" }).disabled).toBe(true);
  expect(call.mock.calls).toHaveLength(1);
});

it("keeps editing local until saving and preserves the force option and saved text", async () => {
  const call = vi.fn().mockResolvedValue(view);
  render(<ProjectInstructions client={{ call } as unknown as RpcClient} workspaceId="project" />);
  const editor = screen.getByRole<HTMLTextAreaElement>("textbox", { name: /编辑 AGENTS.md/ });
  await waitFor(() => expect(editor.disabled).toBe(false));
  const content = preview + "\n最后一行保留。\n";
  fireEvent.change(editor, { target: { value: content } });
  fireEvent.click(screen.getByRole("checkbox", { name: "允许保存可能含密钥或内网地址的内容" }));
  expect(call).toHaveBeenCalledTimes(1);
  fireEvent.click(screen.getByRole("button", { name: "保存" }));
  await waitFor(() => expect(call).toHaveBeenCalledWith("instructions.update", { workspaceId: "project", content, force: true }));
  expect(await screen.findByText("已保存。下一次对话生效。")).toBeTruthy();
});

it("reloads only when requested and leaves read errors visible", async () => {
  const call = vi.fn().mockResolvedValueOnce(view).mockRejectedValueOnce(new Error("连接已断开"));
  render(<ProjectInstructions client={{ call } as unknown as RpcClient} workspaceId="project" />);
  const reload = screen.getByRole<HTMLButtonElement>("button", { name: "重新读取" });
  await waitFor(() => expect(reload.disabled).toBe(false));
  fireEvent.click(reload);
  expect(await screen.findByRole("status")).toHaveProperty("textContent", "读取失败：连接已断开");
  expect(call).toHaveBeenCalledTimes(2);
  expect(screen.getByRole<HTMLTextAreaElement>("textbox", { name: /编辑 AGENTS.md/ }).value).toBe(preview);
});

it("preserves every existing disabled-reading and truncation warning", async () => {
  const call = vi.fn().mockResolvedValue({ ...view, settings: { ...view.settings, enabled: false },
    totalBytes: 32768, truncated: true, files: [{ ...view.files[0], truncated: true }] });
  render(<ProjectInstructions client={{ call } as unknown as RpcClient} workspaceId="project" />);
  await screen.findByText("项目指令读取已关闭，下面的内容不会进入上下文。");
  expect(screen.getByText("已达到字节上限，超出部分会被截断并标注。")).toBeTruthy();
  expect(screen.getByText("预览已截断，完整内容请打开文件查看。")).toBeTruthy();
  expect(screen.getByText("25438 字节（已截断）")).toBeTruthy();
});

it("keeps the existing empty-project guidance without making an RPC request", () => {
  const call = vi.fn();
  render(<ProjectInstructions client={{ call } as unknown as RpcClient} workspaceId={null} />);
  expect(screen.getByText("先打开一个项目，再编辑它的 AGENTS.md。")).toBeTruthy();
  expect(screen.queryByRole("textbox")).toBeNull();
  expect(call).not.toHaveBeenCalled();
});
