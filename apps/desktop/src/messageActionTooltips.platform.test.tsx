// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { CopyButton } from "./components/CopyButton";
import { ImageCopyButton } from "./components/ImageCopyButton";
import { SpeakButton } from "./components/SpeakButton";
import { ReplyUsageControl } from "./components/ReplyUsageControl";
import { browserCapabilities } from "./browserWorkbench";
import { isNativeMobileApp } from "./mobileRuntime";
import { isTauriRuntime } from "./runtime";
import type { RpcClient } from "./rpc";

const { invoke, isNativePlatform } = vi.hoisted(() => ({ invoke: vi.fn(), isNativePlatform: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@capacitor/core", () => ({ Capacitor: { isNativePlatform } }));

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
  vi.unstubAllGlobals();
});

it.each([
  ["Tauri desktop", true, false],
  ["iOS Capacitor", false, true],
  ["Android Capacitor", false, true],
  ["Web browser", false, false],
])("renders shared hints without changing platform capabilities: %s", async (_platform, tauri, mobile) => {
  // These are runtime boundary tests, not native engine integration tests.
  vi.stubGlobal("__TAURI_INTERNALS__", tauri ? { invoke } : undefined);
  isNativePlatform.mockReturnValue(mobile);
  expect(isTauriRuntime()).toBe(tauri);
  expect(isNativeMobileApp()).toBe(mobile);
  const call = vi.fn();
  const client = { call } as unknown as RpcClient;
  render(<>
    <CopyButton content="" label="复制消息" />
    <ImageCopyButton path={null} />
    <SpeakButton client={client} text="回复" />
    <ReplyUsageControl usage={null} />
  </>);
  const hints = ["没有可复制的文字", "复制图片", "朗读消息", "查看本轮用量"];
  for (const [index, button] of screen.getAllByRole("button").entries()) {
    fireEvent.pointerEnter(button.parentElement!);
    expect(screen.getByRole("tooltip").textContent).toBe(hints[index]);
    fireEvent.pointerLeave(button.parentElement!);
  }
  expect(invoke).not.toHaveBeenCalled();
  expect(call).not.toHaveBeenCalled();
  if (!tauri) {
    expect(await browserCapabilities()).toEqual({
      navigationControl: false, domSnapshot: false, elementLocators: false, screenshot: false,
      tabs: false, pointerInput: false, independentPointer: false, keyboardInput: false, selectInput: false,
    });
    expect(invoke).not.toHaveBeenCalled();
  }
});
