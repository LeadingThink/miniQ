import { readFileSync } from "node:fs";
import { expect, it } from "vitest";

const timeline = readFileSync(new URL("./components/TimelineEntries.tsx", import.meta.url), "utf8");
const app = readFileSync(new URL("./App.tsx", import.meta.url), "utf8");
const mobileChat = readFileSync(new URL("./components/MobileChat.tsx", import.meta.url), "utf8");
const windowsCapture = readFileSync(new URL("../src-tauri/src/browser_capture/windows.rs", import.meta.url), "utf8");
const macosCapture = readFileSync(new URL("../src-tauri/src/browser_capture/macos.rs", import.meta.url), "utf8");
const androidEntry = readFileSync(new URL("../android/app/src/main/java/com/leadingthink/miniq/MainActivity.java", import.meta.url), "utf8");
const iosEntry = readFileSync(new URL("../ios/App/App/MainViewController.swift", import.meta.url), "utf8");

it("keeps image-only reply actions in the desktop Tauri timeline", () => {
  expect(app).toContain("<ConnectedApp");
  expect(timeline).toContain("artifactReply");
  expect(timeline).toContain("regenerateUserMessage");
  expect(timeline).toContain('aria-label="重新生成"');
  expect(mobileChat).not.toContain("TimelineEntries");
});

it("records the native WebView technology used by every application entry", () => {
  expect(windowsCapture).toContain("WebView2");
  expect(macosCapture).toContain("WKWebView");
  expect(androidEntry).toContain("extends BridgeActivity");
  expect(iosEntry).toContain("CAPBridgeViewController");
});