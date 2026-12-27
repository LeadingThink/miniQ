// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { useSessionModel } from "../hooks/useSessionModel";
import { DEFAULT_MODEL_SETTINGS } from "../modelSelection";
import { isNativeMobileApp } from "../mobileRuntime";
import { isTauriRuntime } from "../runtime";
import type { RpcClient } from "../rpc";
import { SessionModelControls } from "./SessionModelControls";

const { invoke, isNativePlatform } = vi.hoisted(() => ({ invoke: vi.fn(), isNativePlatform: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@capacitor/core", () => ({ Capacitor: { isNativePlatform } }));

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.clearAllMocks();
  vi.unstubAllGlobals();
});

const platforms = [
  { platform: "Windows / WebView2", tauri: true, mobile: false },
  { platform: "macOS / WKWebView", tauri: true, mobile: false },
  { platform: "Linux / WebKitGTK", tauri: true, mobile: false },
  { platform: "Web browser", tauri: false, mobile: false },
  { platform: "iOS / Capacitor WKWebView", tauri: false, mobile: true },
  { platform: "Android / Capacitor WebView", tauri: false, mobile: true },
];

function setupRuntime(tauri: boolean, mobile: boolean) {
  vi.stubGlobal("__TAURI_INTERNALS__", tauri ? { invoke } : undefined);
  isNativePlatform.mockReturnValue(mobile);
  vi.stubGlobal("matchMedia", () => ({ matches: mobile, addEventListener: vi.fn(), removeEventListener: vi.fn() }));
  HTMLDialogElement.prototype.showModal = function () { this.open = true; };
  HTMLDialogElement.prototype.close = function () { this.open = false; };
  expect(isTauriRuntime()).toBe(tauri);
  expect(isNativeMobileApp()).toBe(mobile);
}

it.each(platforms)("dismisses after a media selection without native automation on $platform", async ({ tauri, mobile }) => {
  // Runtime boundary coverage; jsdom does not execute the native WebView engines.
  setupRuntime(tauri, mobile);
  const preferences = { image: "flux-2-turbo", video: "", speech: "", music: "" };
  const call = vi.fn(async (method: string, params?: unknown) => {
    if (method === "model.list") return { models: ["gpt-test"] };
    if (method === "model.describe") return { reasoningEfforts: [] };
    if (method === "media.capabilities") return {
      configured: true,
      snapshot: { models: [{ id: "flux-2-turbo", kind: "image" }, { id: "gpt-image-2", kind: "image" }] },
    };
    if (method === "media.preferences.get") return preferences;
    if (method === "media.preferences.update") return params;
    return { models: {} };
  });
  const update = vi.fn();
  const model = {
    settings: DEFAULT_MODEL_SETTINGS, effective: { ...DEFAULT_MODEL_SETTINGS, model: "gpt-test" },
    ready: true, pending: false, error: null, update, reload: vi.fn(),
  } as unknown as ReturnType<typeof useSessionModel>;
  render(<>
    <div data-testid="conversation-blank" />
    <SessionModelControls client={{ call } as unknown as RpcClient} model={model} busy={false} />
  </>);
  const trigger = screen.getByRole("button", { name: "选择模型和思考强度" });
  fireEvent.click(trigger);
  if (mobile) fireEvent.click(await screen.findByRole("option", { name: "gpt-test" }));
  fireEvent.click(await screen.findByRole("button", { name: "图片" }));
  const option = screen.getByRole("option", { name: "gpt-image-2" });
  fireEvent.mouseDown(option);
  fireEvent.click(option);
  await waitFor(() => expect(call).toHaveBeenCalledWith("media.preferences.update", { ...preferences, image: "gpt-image-2" }));
  await waitFor(() => expect(screen.getByRole("button", { name: "图片" }).textContent).toContain("gpt-image-2"));
  const dialog = screen.getByRole("dialog", { name: "选择会话模型" });
  if (mobile) {
    vi.spyOn(dialog, "getBoundingClientRect").mockReturnValue({ left: 20, right: 400, top: 20, bottom: 600 } as DOMRect);
    fireEvent.click(dialog, { clientX: 10, clientY: 620 });
    expect(document.activeElement).toBe(trigger);
  } else {
    // The transparent area beneath the shorter menu must target the conversation.
    fireEvent.mouseDown(screen.getByTestId("conversation-blank"));
  }
  expect(screen.queryByRole("dialog", { name: "选择会话模型" })).toBeNull();
  expect(trigger.getAttribute("aria-expanded")).toBe("false");
  expect(call.mock.calls.filter(([method]) => method === "media.preferences.update")).toHaveLength(1);
  expect(update).not.toHaveBeenCalled();
  expect(invoke).not.toHaveBeenCalled();
});

it.each(platforms)("configures both roles before saving on $platform", async ({ tauri, mobile }) => {
  setupRuntime(tauri, mobile);
  const call = vi.fn(async (method: string) => {
    if (method === "media.preferences.get") return { image: "", video: "", speech: "", music: "" };
    if (method === "model.list") return { models: ["gpt-6.3-astra", "gpt-6.2-sol"] };
    if (method === "model.describe") return { reasoningEfforts: ["low", "medium", "high"] };
    return { models: {} };
  });
  const update = vi.fn().mockResolvedValue(undefined);
  const model = {
    settings: DEFAULT_MODEL_SETTINGS, effective: null, ready: true, pending: false, error: null, update, reload: vi.fn(),
  } as unknown as ReturnType<typeof useSessionModel>;
  render(<SessionModelControls client={{ call } as unknown as RpcClient} model={model} busy={false} />);
  fireEvent.click(screen.getByRole("button", { name: "选择模型和思考强度" }));
  const main = screen.getByRole("button", { name: "主 Agent 模型" });
  const child = screen.getByRole("button", { name: "子 Agent 模型" });
  expect(main.compareDocumentPosition(child) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect(main.textContent).toContain("gpt-6.3-astra高");
  expect(child.textContent).toContain("gpt-6.3-astra中");
  fireEvent.click(main);
  fireEvent.click(await screen.findByRole("option", { name: "gpt-6.3-astra" }));
  expect((await screen.findByRole("button", { name: "高" })).getAttribute("aria-pressed")).toBe("true");
  fireEvent.click(screen.getByRole("button", { name: "下一步" }));
  expect(update).not.toHaveBeenCalled();
  expect(child.getAttribute("aria-expanded")).toBe("true");
  expect((await screen.findByRole("button", { name: "中" })).getAttribute("aria-pressed")).toBe("true");
  fireEvent.click(screen.getByRole("option", { name: "gpt-6.3-astra" }));
  fireEvent.click(await screen.findByRole("button", { name: "低" }));
  expect(main.textContent).toContain("高");
  expect(child.textContent).toContain("低");
  fireEvent.click(screen.getByRole("button", { name: "完成" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(update).toHaveBeenCalledExactlyOnceWith({
    model: "gpt-6.3-astra", reasoningEffort: "high", apiProtocol: "auto",
    subagentModel: "gpt-6.3-astra", subagentReasoningEffort: "low",
  });
  expect(invoke).not.toHaveBeenCalled();
});
