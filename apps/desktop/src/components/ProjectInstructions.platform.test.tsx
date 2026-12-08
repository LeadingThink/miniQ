// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { RpcClient } from "../rpc";
import { SettingsPanel } from "./Settings";

const native = vi.hoisted(() => ({ mobile: false, desktop: false }));
vi.mock("../mobileRuntime", async (original) => ({
  ...await original<typeof import("../mobileRuntime")>(), isNativeMobileApp: () => native.mobile,
}));
vi.mock("../runtime", () => ({ isTauriRuntime: () => native.desktop }));

afterEach(() => { cleanup(); native.mobile = false; native.desktop = false; });

it.each([
  ["Tauri desktop", "local", false, true],
  ["remote web workbench", "remote", false, false],
  ["Capacitor remote workbench", "remote", true, false],
] as const)("keeps project instruction editing in the shared settings entry on %s", async (_entry, mode, mobile, desktop) => {
  native.mobile = mobile;
  native.desktop = desktop;
  const call = vi.fn(async (method: string) => method === "instructions.get" ? {
    workspacePath: "/work/项目", settings: { enabled: true, filenames: ["AGENTS.override.md", "AGENTS.md"], maxBytes: 32768 },
    files: [{ path: "/work/项目/AGENTS.md", bytes: 4, truncated: false }], totalBytes: 4, preview: "规则。",
  } : {});
  render(<SettingsPanel client={{ mode, call } as unknown as RpcClient} workspaceId="project" initialTab="instructions"
    theme="amber" onThemeChange={() => {}} onClose={() => {}} />);
  expect(screen.getByRole("tab", { name: "项目指令" }).getAttribute("aria-selected")).toBe("true");
  const panel = screen.getByRole("tabpanel", { name: "项目指令" });
  const editor = screen.getByRole<HTMLTextAreaElement>("textbox", { name: /编辑 AGENTS.md/ });
  await waitFor(() => expect(editor.value).toBe("规则。"));
  expect(panel.contains(editor)).toBe(true);
  fireEvent.change(editor, { target: { value: "新的完整规则。" } });
  fireEvent.click(screen.getByRole("button", { name: "保存" }));
  await waitFor(() => expect(call).toHaveBeenCalledWith("instructions.update", {
    workspaceId: "project", content: "新的完整规则。", force: false,
  }));
  expect(screen.queryByRole("button", { name: "保存并返回" })).toBeNull();
});

it("uses theme tokens and pane-based reflow without hiding or clipping instruction paths", () => {
  const css = readFileSync(resolve("src/components/ProjectInstructions.css"), "utf8");
  expect(css).toContain("container-type: inline-size");
  expect(css).toContain("@container project-instructions");
  expect(css).toMatch(/\.project-instructions \.settings-file-list code\s*\{[^}]*overflow-wrap:\s*anywhere/s);
  expect(css).toMatch(/\.project-instructions \.settings-code-input\s*\{[^}]*resize:\s*vertical/s);
  expect(css).toContain(":focus-within");
  expect(css).toContain("pointer: coarse");
  expect(css).not.toMatch(/text-overflow:\s*ellipsis|line-clamp|#[\da-f]{3,8}\b|rgba?\(/i);
});
