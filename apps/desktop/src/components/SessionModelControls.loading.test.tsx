// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { useSessionModel } from "../hooks/useSessionModel";
import { DEFAULT_MODEL_SETTINGS } from "../modelSelection";
import type { RpcClient } from "../rpc";
import { SessionModelControls } from "./SessionModelControls";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

it.each([false, true])("defers remote model requests until their controls are visible, touch=%s", async (touch) => {
  vi.stubGlobal("matchMedia", () => ({ matches: touch, addEventListener: vi.fn(), removeEventListener: vi.fn() }));
  HTMLDialogElement.prototype.showModal = function () {
    this.open = true;
  };
  HTMLDialogElement.prototype.close = function () {
    this.open = false;
  };
  let descriptionSignal: AbortSignal | undefined;
  const signals = new Map<string, AbortSignal>();
  const call = vi.fn((method: string, _params?: unknown, options?: { signal: AbortSignal }) => {
    if (options?.signal) signals.set(method, options.signal);
    if (method === "media.preferences.get") return Promise.resolve({ image: "", video: "", speech: "", music: "" });
    if (method === "model.list") return Promise.resolve({ models: ["gpt-test"] });
    if (method === "model.describe") {
      descriptionSignal = options?.signal;
      return new Promise((_resolve, reject) => {
        options?.signal.addEventListener("abort", () => reject(new DOMException("Cancelled", "AbortError")));
      });
    }
    return Promise.resolve({});
  });
  const model = {
    settings: DEFAULT_MODEL_SETTINGS,
    effective: { ...DEFAULT_MODEL_SETTINGS, model: "gpt-test" },
    ready: true,
    pending: false,
    error: null,
    update: vi.fn(),
    reload: vi.fn(),
  } as unknown as ReturnType<typeof useSessionModel>;
  render(<SessionModelControls client={{ call } as unknown as RpcClient} model={model} busy={false} />);
  await act(async () => {});
  expect(call).not.toHaveBeenCalled();
  expect(screen.getByRole<HTMLButtonElement>("button", { name: "选择模型和思考强度" }).disabled).toBe(false);

  fireEvent.click(screen.getByRole("button", { name: "选择模型和思考强度" }));
  if (!touch) {
    expect(call.mock.calls.some(([method]) => method === "model.list")).toBe(false);
    expect(call.mock.calls.some(([method]) => method === "model.describe")).toBe(false);
    fireEvent.click(screen.getByRole("button", { name: "主 Agent 模型" }));
  }
  const option = await screen.findByRole("option", { name: "gpt-test" });
  if (touch) {
    expect(call.mock.calls.some(([method]) => method === "model.describe")).toBe(false);
    fireEvent.click(option);
  }
  await waitFor(() => expect(descriptionSignal).toBeDefined());
  expect(screen.getByText("读取档位…")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "关闭模型选择" }));
  expect(descriptionSignal?.aborted).toBe(true);
  expect([...signals.keys()].sort()).toEqual([
    "media.capabilities",
    "media.preferences.get",
    "model.describe",
    "model.intelligence",
    "model.list",
    "model.performance",
  ]);
  for (const signal of signals.values()) expect(signal.aborted).toBe(true);
  await act(async () => {});
  expect(screen.queryByRole("alert")).toBeNull();
});
