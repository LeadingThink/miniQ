import { afterEach, describe, expect, it, vi } from "vitest";
import { browserCapabilities, evaluateBrowser, screenshotBrowser } from "./browserWorkbench";
import { loadShare } from "./sharing";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
afterEach(() => {
  vi.resetAllMocks();
  vi.unstubAllGlobals();
});

describe("browser automation platform boundary", () => {
  it.each(["web", "ios", "android"])("reads a share on %s without local browser automation", async (platform) => {
    vi.stubGlobal("window", platform === "web" ? {} : { Capacitor: { getPlatform: () => platform } });
    const id = "a".repeat(32);
    const page = {
      id, title: "构建记录", published: true, files: [], messageCount: 1, nextPage: null,
      createdAt: "2026-12-01", expiresAt: "2026-12-31",
      messages: [{ role: "assistant", content: "会话正文", createdAt: "2026-12-01" }],
    };
    vi.stubGlobal("fetch", vi.fn().mockResolvedValue(new Response(JSON.stringify(page))));
    expect(await loadShare(id, 0, new AbortController().signal)).toEqual(page);
    expect(await browserCapabilities()).toEqual({
      navigationControl: false, domSnapshot: false, elementLocators: false, screenshot: false,
      tabs: false, pointerInput: false, independentPointer: false, keyboardInput: false, selectInput: false,
    });
    await expect(evaluateBrowser("view", "script")).rejects.toThrow("DOM 自动化");
    await expect(screenshotBrowser("view")).rejects.toThrow("截图");
    expect(invoke).not.toHaveBeenCalled();
  });

  it("uses the native driver's reported capability contract", async () => {
    vi.stubGlobal("window", { __TAURI_INTERNALS__: {} });
    const flags = { domSnapshot: true, elementLocators: true, independentPointer: true, screenshot: false };
    invoke.mockResolvedValue(flags);
    expect(await browserCapabilities()).toBe(flags);
    expect(invoke).toHaveBeenCalledWith("browser_capabilities", {});
  });
});
