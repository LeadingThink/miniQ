// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { useSessionModel } from "../hooks/useSessionModel";
import type { RpcClient } from "../rpc";
import { SessionModelControls } from "./SessionModelControls";
import { DEFAULT_MODEL_ID, DEFAULT_MODEL_SETTINGS } from "../modelSelection";

beforeEach(() => window.localStorage.clear());
afterEach(cleanup);

function modelCall(handler: (method: string) => Promise<unknown>) {
  return vi.fn((method: string) => {
    if (method === "media.preferences.get") return Promise.resolve({ image: "", video: "", speech: "", music: "" });
    if (method === "media.capabilities") return Promise.resolve({ configured: false, snapshot: null });
    return handler(method);
  });
}

function openPicker() {
  fireEvent.click(screen.getByRole("button", { name: "选择模型和思考强度" }));
  fireEvent.click(screen.getByRole("button", { name: "主 Agent 模型" }));
}

it("opens at the current model and saves explicit choices on Done", async () => {
  const call = modelCall((method: string) => {
    if (method === "model.list") {
      return Promise.resolve({
        models: ["gpt-5.6-sol", "claude-sonnet", "deepseek-chat"],
      });
    }
    return Promise.resolve({
      model: "gpt-5.6-sol",
      apiProtocol: "responses",
      reasoningEfforts: [],
      maxContextTokens: 1_000_000,
      maxOutputTokens: 128_000,
    });
  });
  const client = {
    call,
  } as unknown as RpcClient;
  const model = {
    settings: {
      subagentModel: "gpt-5.6-sol",
      model: null,
      apiProtocol: "auto" as const,
      reasoningEffort: null,
    },
    effective: {
      model: "gpt-5.6-sol",
      apiProtocol: "responses" as const,
      reasoningEffort: null,
    },
    ready: true,
    pending: false,
    error: null,
    update: vi.fn().mockResolvedValue(undefined),
    reload: vi.fn(),
  } as unknown as ReturnType<typeof useSessionModel>;

  render(<SessionModelControls client={client} model={model} busy={false} />);
  expect(call.mock.calls.some(([method]) => method === "model.list")).toBe(false);
  openPicker();

  const select = await screen.findByRole("textbox", { name: "模型 ID" });
  expect((select as HTMLInputElement).value).toBe("");

  const list = screen.getByRole("listbox", { name: "主 Agent 模型列表" });
  const panel = document.querySelector(".session-model-popover");
  expect(panel?.closest(".session-model-surface-portal")).toBeTruthy();
  expect(panel?.closest(".session-model-controls")).toBeNull();
  await waitFor(() => expect(screen.getByRole("option", { name: "gpt-5.6-sol" })).toBeTruthy());
  expect(call).toHaveBeenCalledWith("model.list", undefined, { signal: expect.any(AbortSignal) });
  expect(list.className).toContain("model-picker-list");
  expect(screen.getByRole("option", { name: "gpt-5.6-sol" }).getAttribute("aria-selected")).toBe("true");
  const selectedOption = screen.getByRole("option", { name: "gpt-5.6-sol" });
  expect(selectedOption.closest(".model-picker-row")?.classList.contains("selected")).toBe(true);
  expect(selectedOption.querySelector("svg")).toBeTruthy();
  expect(screen.queryByRole("option", { name: "claude-sonnet" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Anthropic" }));
  expect(screen.getByRole("option", { name: "claude-sonnet" })).toBeTruthy();
  expect(screen.queryByRole("option", { name: "gpt-5.6-sol" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "DeepSeek" }));
  expect(screen.getByRole("option", { name: "deepseek-chat" })).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: "Anthropic" }));
  fireEvent.click(screen.getByRole("option", { name: "claude-sonnet" }));
  fireEvent.click(screen.getByRole("button", { name: "完成" }));
  await waitFor(() =>
    expect(model.update).toHaveBeenCalledExactlyOnceWith({
      subagentModel: "gpt-5.6-sol",
      subagentReasoningEffort: null,
      model: "claude-sonnet",
      apiProtocol: "auto",
      reasoningEffort: null,
    }),
  );
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

  openPicker();
  await waitFor(() => expect(screen.getAllByRole("option")).toHaveLength(1));
  expect(screen.getByRole("option", { name: "gpt-5.6-sol" })).toBeTruthy();
});

it("saves a main-agent change without requiring a child-agent selection", async () => {
  const call = modelCall((method: string) => {
    if (method === "model.list") return Promise.resolve({ models: ["main-new", "child-existing"] });
    return Promise.resolve({ reasoningEfforts: [] });
  });
  const update = vi.fn().mockResolvedValue(undefined);
  const model = {
    settings: { ...DEFAULT_MODEL_SETTINGS, subagentModel: "child-existing" },
    effective: { ...DEFAULT_MODEL_SETTINGS, model: "main-old" },
    ready: true,
    pending: false,
    error: null,
    update,
    reload: vi.fn(),
  } as unknown as ReturnType<typeof useSessionModel>;

  render(<SessionModelControls client={{ call } as unknown as RpcClient} model={model} busy={false} />);
  openPicker();
  fireEvent.click(await screen.findByRole("option", { name: "main-new" }));
  fireEvent.click(screen.getByRole("button", { name: "完成" }));

  await waitFor(() => expect(update).toHaveBeenCalledExactlyOnceWith({
    model: "main-new",
    reasoningEffort: null,
    apiProtocol: "auto",
    subagentModel: "child-existing",
    subagentReasoningEffort: null,
  }));
  expect(screen.queryByRole("button", { name: "下一步" })).toBeNull();
});

it("shows multimodal entries at the first level and persists a selection in the second level", async () => {
  const preferences = {
    image: "image-old",
    video: "video-a",
    speech: "speech-a",
    music: "music-a",
  };
  const call = vi.fn((method: string, params?: unknown) => {
    if (method === "model.list") return Promise.resolve({ models: ["gpt-5.6-sol"] });
    if (method === "model.performance") return Promise.resolve({ models: {} });
    if (method === "media.capabilities")
      return Promise.resolve({
        configured: true,
        freshness: "fresh",
        lastError: null,
        snapshot: {
          models: [
            { id: "image-old", kind: "image" },
            { id: "image-new", kind: "image" },
            { id: "speech-a", kind: "tts" },
            { id: "transcribe-a", kind: "transcription" },
          ],
        },
      });
    if (method === "media.preferences.get") return Promise.resolve(preferences);
    if (method === "media.preferences.update") return Promise.resolve(params);
    return Promise.resolve({ reasoningEfforts: [] });
  });
  const client = { call } as unknown as RpcClient;
  const model = {
    settings: { ...DEFAULT_MODEL_SETTINGS },
    effective: { ...DEFAULT_MODEL_SETTINGS, model: "gpt-5.6-sol" },
    ready: true,
    pending: false,
    error: null,
    update: vi.fn(),
    reload: vi.fn(),
  } as unknown as ReturnType<typeof useSessionModel>;

  render(<SessionModelControls client={client} model={model} busy={false} sessionId="session-1" />);
  fireEvent.click(screen.getByRole("button", { name: "选择模型和思考强度" }));
  const image = await screen.findByRole("button", { name: "图片" });
  expect(screen.queryByRole("listbox")).toBeNull();
  expect(screen.getByText("多模态模型")).toBeTruthy();
  expect(screen.getByRole("button", { name: "主 Agent 模型" }).getAttribute("aria-expanded")).toBe("false");
  expect(screen.getByRole("button", { name: "视频" }).textContent).toContain("video-a");
  expect(screen.getByRole("button", { name: "语音" }).textContent).toContain("speech-a");
  expect(screen.getByRole("button", { name: "音乐" }).textContent).toContain("music-a");
  fireEvent.click(image);
  expect(screen.getByRole("region", { name: "图片模型选择" })).toBeTruthy();
  expect(screen.queryByRole("listbox", { name: "主 Agent 模型列表" })).toBeNull();
  fireEvent.click(await screen.findByRole("option", { name: "image-new" }));

  await waitFor(() => expect(call).toHaveBeenCalledWith("media.capabilities", { sessionId: "session-1" }, { signal: expect.any(AbortSignal) }));
  await waitFor(() =>
    expect(call).toHaveBeenCalledWith("media.preferences.update", {
      ...preferences,
      image: "image-new",
    }),
  );
  expect(screen.getByRole("dialog")).toBeTruthy();
  expect(screen.queryByRole("option", { name: "transcribe-a" })).toBeNull();
});

it("filters the model catalog as the user types and closes on Escape", async () => {
  const call = modelCall((method: string) =>
    method === "model.list"
      ? Promise.resolve({ models: ["gpt-5.6-sol", "claude-sonnet", "gpt-image-2"] })
      : Promise.resolve({ model: "gpt-5.6-sol", apiProtocol: "responses", reasoningEfforts: [] }),
  );
  const client = { call } as unknown as RpcClient;
  const model = {
    settings: { ...DEFAULT_MODEL_SETTINGS },
    effective: { model: "gpt-5.6-sol", apiProtocol: "responses", reasoningEffort: null },
    ready: true,
    pending: false,
    error: null,
    update: vi.fn(),
    reload: vi.fn(),
  } as unknown as ReturnType<typeof useSessionModel>;
  render(<SessionModelControls client={client} model={model} busy={false} />);
  openPicker();
  let input = await screen.findByRole("textbox", { name: "模型 ID" });
  await waitFor(() => expect(screen.getByRole("option", { name: "gpt-5.6-sol" })).toBeTruthy());
  input = screen.getByRole("textbox", { name: "模型 ID" });
  fireEvent.change(input, { target: { value: "claude" } });
  expect(screen.getByRole("option", { name: "claude-sonnet" })).toBeTruthy();
  expect(screen.queryByRole("option", { name: "gpt-5.6-sol" })).toBeNull();
  expect(screen.queryByRole("option", { name: "gpt-image-2" })).toBeNull();
  fireEvent.keyDown(input, { key: "Escape" });
  expect(screen.queryByRole("listbox")).toBeNull();
  fireEvent.keyDown(screen.getByRole("button", { name: "主 Agent 模型" }), { key: "Escape" });
  expect(screen.queryByRole("dialog")).toBeNull();
  openPicker();
  expect(screen.getAllByRole("option")).toHaveLength(2);
  expect((screen.getByRole("textbox", { name: "模型 ID" }) as HTMLInputElement).value).toBe("");
});

it("groups desktop models by provider and keeps favorites available", async () => {
  const client = {
    call: modelCall((method: string) =>
      method === "model.list"
        ? Promise.resolve({ models: ["gpt-5.6-sol", "claude-sonnet", "deepseek-chat", "custom-model"] })
        : Promise.resolve({ reasoningEfforts: [] }),
    ),
  } as unknown as RpcClient;
  const model = {
    settings: { ...DEFAULT_MODEL_SETTINGS },
    effective: { ...DEFAULT_MODEL_SETTINGS, model: "gpt-5.6-sol" },
    ready: true,
    pending: false,
    error: null,
    update: vi.fn(),
    reload: vi.fn(),
  } as unknown as ReturnType<typeof useSessionModel>;
  render(<SessionModelControls client={client} model={model} busy={false} />);
  openPicker();
  await screen.findByRole("option", { name: "gpt-5.6-sol" });
  expect(screen.getByRole("button", { name: "收藏" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "OpenAI" }).getAttribute("aria-pressed")).toBe("true");
  expect(screen.getByRole("button", { name: "Anthropic" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "DeepSeek" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "其他" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Anthropic" }));
  expect(screen.getByRole("option", { name: "claude-sonnet" })).toBeTruthy();
  expect(screen.queryByRole("option", { name: "gpt-5.6-sol" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "其他" }));
  expect(screen.getByRole("option", { name: "custom-model" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "OpenAI" }));
  const favoriteButton = screen.getByRole("button", { name: "收藏 gpt-5.6-sol" });
  expect(favoriteButton.getAttribute("aria-pressed")).toBe("false");
  fireEvent.click(favoriteButton);
  expect(screen.getByRole("button", { name: "取消收藏 gpt-5.6-sol" }).getAttribute("aria-pressed")).toBe("true");
  fireEvent.click(screen.getByRole("button", { name: "收藏" }));
  expect(screen.getByRole("option", { name: "gpt-5.6-sol" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "取消收藏 gpt-5.6-sol" })).toBeTruthy();
  expect(screen.queryByRole("button", { name: "旧模型" })).toBeNull();
  expect(screen.queryByRole("button", { name: "推荐模型" })).toBeNull();
});

it("shows availability statistics beside every desktop model", async () => {
  const client = {
    call: modelCall((method: string) => {
      if (method === "model.list") return Promise.resolve({ models: ["gpt-5.6-sol", "gpt-6-luna"] });
      if (method === "model.intelligence")
        return Promise.resolve({
          models: { "gpt-5.6-sol": { score: 49, version: "v5.0.2", description: "强生产级" } },
        });
      if (method === "model.performance")
        return Promise.resolve({
          windowHours: 72,
          models: {
            "gpt-5.6-sol": {
              availability: 99.94,
              throughput: 97.7,
              samples: 9511,
              series: [
                { ts: 1793095200, availability: 100, samples: 98 },
                { ts: 1793098800, availability: null, samples: 0 },
              ],
            },
          },
        });
      return Promise.resolve({ reasoningEfforts: [] });
    }),
  } as unknown as RpcClient;
  const model = {
    settings: { ...DEFAULT_MODEL_SETTINGS },
    effective: { ...DEFAULT_MODEL_SETTINGS, model: "gpt-5.6-sol" },
    ready: true,
    pending: false,
    error: null,
    update: vi.fn(),
    reload: vi.fn(),
  } as unknown as ReturnType<typeof useSessionModel>;

  render(<SessionModelControls client={client} model={model} busy={false} />);
  openPicker();
  await screen.findByRole("option", { name: "gpt-5.6-sol" });

  expect(screen.getByLabelText("gpt-5.6-sol 可用性 99.94%")).toBeTruthy();
  const badge = screen.getByText("智能分 49 · AA v5");
  expect(badge.previousElementSibling?.textContent).toBe("gpt-5.6-sol");
  expect(badge.nextElementSibling?.getAttribute("aria-label")).toBe("gpt-5.6-sol 可用性 99.94%");
  expect(screen.getByText("智能分 暂无")).toBeTruthy();
  expect(screen.getByLabelText("gpt-6-luna 暂无可用性统计")).toBeTruthy();
  expect(screen.queryByText("吞吐")).toBeNull();
  expect(document.querySelector(".model-performance-chart")).toBeNull();
  expect(client.call).toHaveBeenCalledWith("model.performance", undefined, { signal: expect.any(AbortSignal) });
});

it("keeps model selection available when performance statistics fail", async () => {
  const client = {
    call: modelCall((method: string) => {
      if (method === "model.list") return Promise.resolve({ models: ["gpt-5.6-sol", "gpt-6-luna"] });
      if (method === "model.intelligence") return Promise.reject(new Error("offline"));
      if (method === "model.performance") return Promise.reject(new Error("offline"));
      return Promise.resolve({ reasoningEfforts: [] });
    }),
  } as unknown as RpcClient;
  const update = vi.fn().mockResolvedValue(undefined);
  const model = {
    settings: { ...DEFAULT_MODEL_SETTINGS, subagentModel: "gpt-5.6-sol" },
    effective: { ...DEFAULT_MODEL_SETTINGS, model: "gpt-5.6-sol" },
    ready: true,
    pending: false,
    error: null,
    update,
    reload: vi.fn(),
  } as unknown as ReturnType<typeof useSessionModel>;

  render(<SessionModelControls client={client} model={model} busy={false} />);
  openPicker();
  const option = await screen.findByRole("option", { name: "gpt-6-luna" });
  expect(screen.getByLabelText("gpt-6-luna 暂无可用性统计")).toBeTruthy();
  fireEvent.click(option);
  fireEvent.click(screen.getByRole("button", { name: "完成" }));
  await waitFor(() => expect(update).toHaveBeenCalledWith(expect.objectContaining({ model: "gpt-6-luna" })));
});

it("keeps the desktop panel during a pending save and supports retry after failure", async () => {
  const client = {
    call: modelCall((method: string) =>
      Promise.resolve(method === "model.list" ? { models: ["gpt-test", "claude-test"] } : { reasoningEfforts: [] }),
    ),
  } as unknown as RpcClient;
  let reject!: (error: Error) => void;
  const update = vi
    .fn()
    .mockImplementationOnce(
      () =>
        new Promise<void>((_, fail) => {
          reject = fail;
        }),
    )
    .mockResolvedValue(undefined);
  const model = {
    settings: { ...DEFAULT_MODEL_SETTINGS, subagentModel: "claude-test" },
    effective: { ...DEFAULT_MODEL_SETTINGS, model: "gpt-test" },
    ready: true,
    pending: false,
    error: null,
    update,
    reload: vi.fn(),
  } as unknown as ReturnType<typeof useSessionModel>;
  const view = render(<SessionModelControls client={client} model={model} busy={false} />);
  openPicker();
  await screen.findByRole("button", { name: "Anthropic" });
  fireEvent.click(screen.getByRole("button", { name: "Anthropic" }));
  fireEvent.click(await screen.findByRole("option", { name: "claude-test" }));
  fireEvent.click(screen.getByRole("button", { name: "完成" }));
  view.rerender(<SessionModelControls client={client} model={{ ...model, pending: true }} busy={false} />);
  const panel = document.querySelector(".session-model-popover");
  expect(panel?.getAttribute("aria-busy")).toBe("true");
  reject(new Error("save failed"));
  view.rerender(<SessionModelControls client={client} model={{ ...model, error: "save failed" }} busy={false} />);
  expect(screen.getByRole("alert").textContent).toContain("save failed");
  fireEvent.click(screen.getByRole("option", { name: "claude-test" }));
  fireEvent.click(screen.getByRole("button", { name: "完成" }));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  expect(update).toHaveBeenCalledTimes(2);
});

it("never turns search text into a selectable model or submits it", async () => {
  const client = {
    call: modelCall((method: string) =>
      method === "model.list"
        ? Promise.resolve({ models: ["gpt-5.6-sol"] })
        : Promise.resolve({ model: "gpt-5.6-sol", apiProtocol: "responses", reasoningEfforts: [] }),
    ),
  } as unknown as RpcClient;
  const model = {
    settings: { ...DEFAULT_MODEL_SETTINGS, subagentModel: "gpt-5.6-sol" },
    effective: { model: "gpt-5.6-sol", apiProtocol: "responses", reasoningEffort: null },
    ready: true,
    pending: false,
    error: null,
    update: vi.fn().mockResolvedValue(undefined),
    reload: vi.fn(),
  } as unknown as ReturnType<typeof useSessionModel>;
  render(<SessionModelControls client={client} model={model} busy={false} />);
  openPicker();
  await screen.findByRole("option", { name: "gpt-5.6-sol" });
  const input = screen.getByRole("textbox", { name: "模型 ID" });
  fireEvent.change(input, { target: { value: "gp" } });
  expect(screen.queryByRole("option", { name: "gp" })).toBeNull();
  fireEvent.keyDown(input, { key: "Enter" });
  expect(model.update).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("option", { name: "gpt-5.6-sol" }));
  fireEvent.click(screen.getByRole("button", { name: "完成" }));
  await waitFor(() =>
    expect(model.update).toHaveBeenCalledExactlyOnceWith({
      subagentModel: "gpt-5.6-sol",
      subagentReasoningEffort: null,
      model: "gpt-5.6-sol",
      apiProtocol: "auto",
      reasoningEffort: null,
    }),
  );
  expect(screen.getByRole("button", { name: "选择模型和思考强度" }).getAttribute("aria-expanded")).toBe("false");
});

it("marks the hero model picker to open below its trigger", () => {
  const client = {
    call: vi.fn().mockResolvedValue({ model: "gpt-5.6-sol", apiProtocol: "responses", reasoningEfforts: [] }),
  } as unknown as RpcClient;
  const model = {
    settings: { ...DEFAULT_MODEL_SETTINGS },
    effective: { model: "gpt-5.6-sol", apiProtocol: "responses", reasoningEffort: null },
    ready: true,
    pending: false,
    error: null,
    update: vi.fn(),
    reload: vi.fn(),
  } as unknown as ReturnType<typeof useSessionModel>;

  render(<SessionModelControls client={client} model={model} busy={false} placement="below" />);

  expect(document.querySelector(".session-model-controls")?.classList.contains("popover-below")).toBe(true);
});

it.each([[[]], [["other-model"]]])("never applies a model the catalog does not list when it is %j", async (models) => {
  const client = {
    call: modelCall(async (method: string) => (method === "model.list" ? { models } : { reasoningEfforts: [] })),
  } as unknown as RpcClient;
  const update = vi.fn();
  const model = {
    settings: { ...DEFAULT_MODEL_SETTINGS },
    effective: { ...DEFAULT_MODEL_SETTINGS, model: "missing-model" },
    ready: true,
    pending: false,
    error: null,
    update,
    reload: vi.fn(),
  } as unknown as ReturnType<typeof useSessionModel>;
  render(<SessionModelControls client={client} model={model} busy={false} />);
  openPicker();
  await waitFor(() => expect(screen.queryByText("正在读取模型列表")).toBeNull());
  expect(screen.queryByRole("option", { name: "missing-model" })).toBeNull();
  const done = screen.getByRole<HTMLButtonElement>("button", { name: "完成" });
  expect(done.disabled).toBe(true);
  fireEvent.click(done);
  expect(update).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "恢复默认" }));
  expect(screen.getByRole("button", { name: "主 Agent 模型" }).textContent).toContain(DEFAULT_MODEL_ID);
  expect(screen.getByText(/主 Agent 的 gpt-6.3-astra 不在模型列表中/)).toBeTruthy();
  expect(update).not.toHaveBeenCalled();
});

it("keeps the main model and assigns a separate child-agent model in orchestration mode", async () => {
  const call = modelCall((method: string) => {
    if (method === "model.list") return Promise.resolve({ models: ["gpt-main", "cheap-child"] });
    return Promise.resolve({ model: "gpt-main", apiProtocol: "responses", reasoningEfforts: [] });
  });
  const update = vi.fn().mockResolvedValue(undefined);
  const client = { call } as unknown as RpcClient;
  const model = {
    settings: { ...DEFAULT_MODEL_SETTINGS, model: "gpt-main" },
    effective: { model: "gpt-main", apiProtocol: "responses" as const, reasoningEffort: null },
    ready: true,
    pending: false,
    error: null,
    update,
    reload: vi.fn(),
  } as unknown as ReturnType<typeof useSessionModel>;

  render(<SessionModelControls client={client} model={model} busy={false} />);
  fireEvent.click(screen.getByRole("button", { name: "选择模型和思考强度" }));
  fireEvent.click(screen.getByRole("button", { name: "子 Agent 模型" }));
  fireEvent.click(screen.getByRole("button", { name: "全部模型" }));
  fireEvent.click(await screen.findByRole("option", { name: "cheap-child" }));
  fireEvent.click(screen.getByRole("button", { name: "完成" }));

  await waitFor(() =>
    expect(update).toHaveBeenCalledWith({
      model: "gpt-main",
      apiProtocol: "auto",
      reasoningEffort: null,
      subagentModel: "cheap-child",
      subagentReasoningEffort: null,
    }),
  );
});
