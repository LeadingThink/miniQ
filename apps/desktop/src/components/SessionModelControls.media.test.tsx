// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { readFileSync } from "node:fs";
import type { useSessionModel } from "../hooks/useSessionModel";
import { DEFAULT_MODEL_SETTINGS } from "../modelSelection";
import type { RpcClient } from "../rpc";
import type { MediaModelKind } from "../mediaModelCatalog";
import { SessionModelControls } from "./SessionModelControls";

const preferences = { image: "flux-2-turbo", video: "grok-imagine-video-1.5", speech: "grok-tts", music: "suno-v6" };
const models = [
  { id: "flux-2-turbo", kind: "image" },
  { id: "gpt-image-2", kind: "image" },
  { id: "midjourney", kind: "image" },
  { id: "minimax-h3-image", kind: "image" },
  { id: "grok-imagine-video-1.5", kind: "video" },
  { id: "sora-2", kind: "video" },
  { id: "grok-tts", kind: "tts" },
  { id: "tts-1", kind: "tts" },
  { id: "suno-v6", kind: "music" },
  { id: "custom-music", kind: "music" },
  { id: "transcribe-only", kind: "transcription" },
];

afterEach(() => { cleanup(); vi.unstubAllGlobals(); });

describe.each([false, true])("multimodal provider categories with coarse pointer=%s", (touch) => {
  beforeEach(() => {
    vi.stubGlobal("matchMedia", () => ({ matches: touch, addEventListener: vi.fn(), removeEventListener: vi.fn() }));
    HTMLDialogElement.prototype.showModal = function () { this.open = true; };
    HTMLDialogElement.prototype.close = function () { this.open = false; };
  });

  async function setup() {
    const call = vi.fn(async (method: string, params?: unknown) => {
      if (method === "model.list") return { models: ["gpt-test"] };
      if (method === "model.describe") return { reasoningEfforts: ["high"] };
      if (method === "media.capabilities") return { configured: true, snapshot: { models } };
      if (method === "media.preferences.get") return preferences;
      if (method === "media.preferences.update") return params;
      return { models: {} };
    });
    const model = {
      settings: DEFAULT_MODEL_SETTINGS, effective: { ...DEFAULT_MODEL_SETTINGS, model: "gpt-test" },
      ready: true, pending: false, error: null, update: vi.fn(), reload: vi.fn(),
    } as unknown as ReturnType<typeof useSessionModel>;
    render(<SessionModelControls client={{ call } as unknown as RpcClient} model={model} busy={false} />);
    fireEvent.click(screen.getByRole("button", { name: "选择模型和思考强度" }));
    if (touch) fireEvent.click(await screen.findByRole("option", { name: "gpt-test" }));
    await screen.findByRole("button", { name: "图片" });
    return { call, model };
  }

  it.each([
    { kind: "image", label: "图片", provider: "OpenAI", id: "gpt-image-2" },
    { kind: "video", label: "视频", provider: "OpenAI", id: "sora-2" },
    { kind: "speech", label: "语音", provider: "OpenAI", id: "tts-1" },
    { kind: "music", label: "音乐", provider: "Suno", id: "suno-v6" },
  ] satisfies Array<{ kind: MediaModelKind; label: string; provider: string; id: string }>)(
    "filters $label by provider and saves the exact model ID",
    async ({ kind, label, provider, id }) => {
      const { call, model } = await setup();
      fireEvent.click(screen.getByRole("button", { name: label }));
      const navigation = screen.getByRole("navigation", { name: "模型分类" });
      const tabs = within(navigation);
      if (!touch) expect(navigation.nextElementSibling?.className).toBe("model-picker-search");
      expect(tabs.queryByRole("button", { name: "收藏" })).toBeNull();
      const current = screen.getByRole("button", { name: label });
      const previousIcon = screen.getByRole("option", { name: preferences[kind] }).querySelector("svg")!;
      expect(current.children[2].outerHTML).toBe(previousIcon.outerHTML);
      expect(current.children[3].textContent).toBe(preferences[kind]);
      fireEvent.click(tabs.getByRole("button", { name: provider }));
      const list = within(screen.getByRole("listbox", { name: `${label}模型` }));
      expect(list.getAllByRole("option")).toHaveLength(1);
      const option = list.getByRole("option", { name: id });
      expect(option.firstElementChild?.tagName.toLowerCase()).toBe("svg");
      expect(option.querySelector("span")?.textContent).toBe(id);
      expect(list.queryByRole("option", { name: "transcribe-only" })).toBeNull();
      fireEvent.click(option);
      await waitFor(() => expect(call).toHaveBeenCalledWith("media.preferences.update", { ...preferences, [kind]: id }));
      await waitFor(() => expect(current.children[3].textContent).toBe(id));
      expect(current.children[2].outerHTML).toBe(option.querySelector("svg")!.outerHTML);
      expect(model.update).not.toHaveBeenCalled();
      if (!touch) {
        const dialog = screen.getByRole("dialog", { name: "选择会话模型" });
        fireEvent.mouseDown(current);
        fireEvent.mouseDown(screen.getByRole("region", { name: `${label}模型选择` }));
        expect(screen.getByRole("dialog", { name: "选择会话模型" })).toBe(dialog);
        fireEvent.mouseDown(document.body);
        expect(screen.queryByRole("dialog", { name: "选择会话模型" })).toBeNull();
        expect(call.mock.calls.filter(([method]) => method === "media.preferences.update")).toHaveLength(1);
      }
    },
  );

  it.skipIf(touch)("lets clicks below the shorter primary menu pass through while both panels remain interactive", async () => {
    const style = document.createElement("style");
    style.textContent = readFileSync("src/components/SessionModelDesktopPicker.css", "utf8");
    document.head.append(style);
    try {
      await setup();
      fireEvent.click(screen.getByRole("button", { name: "音乐" }));
      const cascade = screen.getByRole("dialog", { name: "选择会话模型" });
      expect(getComputedStyle(cascade).pointerEvents).toBe("none");
      const primary = screen.getByRole("button", { name: "音乐" }).closest(".session-model-popover")!;
      const catalog = screen.getByRole("region", { name: "音乐模型选择" });
      expect(getComputedStyle(primary).pointerEvents).toBe("auto");
      expect(getComputedStyle(catalog).pointerEvents).toBe("auto");
    } finally {
      style.remove();
    }
  });

  it("shows distinct image providers, searches across them and resets categories when switching kinds", async () => {
    await setup();
    fireEvent.click(screen.getByRole("button", { name: "图片" }));
    const tabs = within(screen.getByRole("navigation", { name: "模型分类" }));
    for (const name of ["Black Forest Labs", "OpenAI", "Midjourney", "MiniMax"]) {
      expect(tabs.getByRole("button", { name }).querySelector("svg")).toBeTruthy();
    }
    fireEvent.click(tabs.getByRole("button", { name: "Black Forest Labs" }));
    expect(within(screen.getByRole("listbox", { name: "图片模型" })).getAllByRole("option")).toHaveLength(1);
    if (!touch) {
      const search = screen.getByRole("textbox", { name: "模型 ID" });
      fireEvent.change(search, { target: { value: "gpt-image" } });
      expect(screen.getByRole("option", { name: "gpt-image-2" })).toBeTruthy();
      fireEvent.click(tabs.getByRole("button", { name: "Midjourney" }));
      expect((search as HTMLInputElement).value).toBe("");
      expect(screen.getByRole("option", { name: "midjourney" })).toBeTruthy();
    }
    fireEvent.click(screen.getByRole("button", { name: "音乐" }));
    expect(screen.queryByRole("button", { name: "Black Forest Labs" })).toBeNull();
    expect(screen.getByRole("button", { name: "全部模型" }).getAttribute("aria-pressed")).toBe("true");
    expect(screen.getByRole("option", { name: "suno-v6" })).toBeTruthy();
  });
});
