// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { RpcClient } from "../rpc";
import type { useSessionModel } from "../hooks/useSessionModel";
import { DEFAULT_MODEL_SETTINGS } from "../modelSelection";
import { SessionModelControls } from "./SessionModelControls";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

function setup(describe: (id: string) => Promise<unknown> = async () => ({ reasoningEfforts: ["low", "high"] })) {
  const call = vi.fn((method: string, params?: { model: string }) => {
    if (method === "model.list") return Promise.resolve({ models: ["minimax-m3", "gpt-5.6-sol"] });
    if (method === "model.describe") return describe(params!.model);
    if (method === "model.performance") return Promise.resolve({ models: {} });
    if (method === "media.capabilities") return Promise.resolve({ configured: false, snapshot: null });
    if (method === "media.preferences.get") return Promise.resolve({ image: "", video: "", speech: "", music: "" });
    return Promise.resolve({ models: {} });
  });
  const model = {
    settings: { ...DEFAULT_MODEL_SETTINGS },
    effective: { ...DEFAULT_MODEL_SETTINGS, model: "minimax-m3" },
    ready: true,
    pending: false,
    error: null,
    update: vi.fn().mockResolvedValue(undefined),
    reload: vi.fn(),
  } as unknown as ReturnType<typeof useSessionModel>;
  render(<SessionModelControls client={{ call } as unknown as RpcClient} model={model} busy={false} />);
  fireEvent.click(screen.getByRole("button", { name: "选择模型和思考强度" }));
  return { model, call };
}

function openAgent() {
  fireEvent.click(screen.getByRole("button", { name: "Agent 模型" }));
}

it("opens only the first level until the Agent entry is activated", async () => {
  setup();
  expect(screen.queryByRole("textbox")).toBeNull();
  expect(screen.queryByRole("listbox")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Agent 模型" }));
  expect(await screen.findByRole("option", { name: "minimax-m3" })).toBeTruthy();
  const root = document.querySelector(".model-picker-primary")!;
  const catalog = screen.getByRole("region", { name: "Agent 模型选择" });
  expect(root.nextElementSibling).toBe(catalog);
  expect(root.contains(catalog)).toBe(false);
  expect(screen.getByRole("group", { name: "模型设置" }).closest(".model-picker-catalog")).toBe(catalog);
  expect(document.querySelector(".model-picker-submenu")).toBeNull();
});

it("shows the provider default when reasoning levels are unavailable", async () => {
  const { model } = setup(async () => ({ reasoningEfforts: [] }));
  openAgent();
  expect(await screen.findByText("该模型不支持调整")).toBeTruthy();
  expect(model.update).not.toHaveBeenCalled();
});

it("previews a different model and applies its effort from the second-level footer", async () => {
  const { model } = setup(async (id) => ({ reasoningEfforts: id.startsWith("gpt") ? ["high"] : ["low"] }));
  openAgent();
  await screen.findByRole("option", { name: "minimax-m3" });
  fireEvent.click(screen.getByRole("button", { name: "OpenAI" }));
  fireEvent.mouseEnter(screen.getByRole("option", { name: "gpt-5.6-sol" }));
  const settings = screen.getByRole("group", { name: "模型设置" });
  const high = await within(settings).findByRole("button", { name: "高" });
  expect(settings.textContent).toContain("gpt-5.6-sol");
  fireEvent.mouseDown(high);
  expect(screen.getByRole("dialog", { name: "选择会话模型" })).toBeTruthy();
  fireEvent.click(high);
  await waitFor(() =>
    expect(model.update).toHaveBeenCalledExactlyOnceWith({
      ...DEFAULT_MODEL_SETTINGS,
      model: "gpt-5.6-sol",
      reasoningEffort: "high",
    }),
  );
});

it("keeps the catalog open across pointer movement and provider changes", async () => {
  const { model } = setup();
  openAgent();
  const option = await screen.findByRole("option", { name: "minimax-m3" });
  fireEvent.mouseEnter(option);
  fireEvent.mouseLeave(option);
  fireEvent.click(screen.getByRole("button", { name: "OpenAI" }));
  expect(screen.getByRole("option", { name: "gpt-5.6-sol" })).toBeTruthy();
  expect(screen.getByRole("group", { name: "模型设置" })).toBeTruthy();
  expect(model.update).not.toHaveBeenCalled();
});

it("retries reasoning failures and returns keyboard focus one level on Escape", async () => {
  let fail = true;
  setup(async () => {
    if (fail) throw new Error("offline");
    return { reasoningEfforts: ["high"] };
  });
  openAgent();
  const alert = await within(screen.getByRole("group", { name: "模型设置" })).findByRole("alert");
  fail = false;
  fireEvent.click(within(alert).getByRole("button", { name: "重试" }));
  fireEvent.keyDown(await screen.findByRole("button", { name: "高" }), { key: "Escape" });
  expect(screen.queryByRole("region", { name: "Agent 模型选择" })).toBeNull();
  expect(document.activeElement).toBe(screen.getByRole("button", { name: "Agent 模型" }));
  expect(screen.getByRole("dialog")).toBeTruthy();
  fireEvent.keyDown(document.activeElement!, { key: "Escape" });
  expect(screen.queryByRole("dialog")).toBeNull();
});

it("keeps search inside the second level and closes both levels on outside clicks", async () => {
  setup();
  openAgent();
  await screen.findByRole("option", { name: "minimax-m3" });
  fireEvent.change(screen.getByRole("textbox", { name: "模型 ID" }), { target: { value: "gpt" } });
  expect(screen.getByRole("option", { name: "gpt-5.6-sol" })).toBeTruthy();
  expect(screen.queryByRole("option", { name: "minimax-m3" })).toBeNull();
  expect(screen.getByRole("button", { name: "Agent 模型" }).getAttribute("aria-expanded")).toBe("true");
  fireEvent.mouseDown(document.body);
  expect(screen.queryByRole("dialog")).toBeNull();
});

it("distinguishes loading from unavailable reasoning levels", async () => {
  setup(() => new Promise(() => {}));
  openAgent();
  await screen.findByRole("option", { name: "minimax-m3" });
  expect(screen.getByText("读取档位…")).toBeTruthy();
  expect(screen.queryByText("该模型不支持调整")).toBeNull();
});

it("opens the catalog with the keyboard and searches all providers", async () => {
  setup();
  const agent = screen.getByRole("button", { name: "Agent 模型" });
  fireEvent.keyDown(agent, { key: "ArrowRight" });
  await screen.findByRole("option", { name: "minimax-m3" });
  fireEvent.keyDown(agent, { key: "ArrowRight" });
  expect(document.activeElement).toBe(screen.getByRole("textbox", { name: "模型 ID" }));
  fireEvent.click(screen.getByRole("button", { name: "全部模型" }));
  expect(screen.getAllByRole("option")).toHaveLength(2);
});
