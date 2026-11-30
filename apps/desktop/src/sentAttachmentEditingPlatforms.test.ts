import { readFileSync } from "node:fs";
import { expect, it } from "vitest";

const editor = readFileSync(new URL("./components/SentMessageEditor.tsx", import.meta.url), "utf8");
const timeline = readFileSync(new URL("./components/TimelineEntries.tsx", import.meta.url), "utf8");
const app = readFileSync(new URL("./App.tsx", import.meta.url), "utf8");
const main = readFileSync(new URL("./main.tsx", import.meta.url), "utf8");
const mobileEntry = readFileSync(new URL("./components/MobileEntry.tsx", import.meta.url), "utf8");
const mobileChat = readFileSync(new URL("./components/MobileChat.tsx", import.meta.url), "utf8");
const capacitor = readFileSync(new URL("../capacitor.config.ts", import.meta.url), "utf8");
const tauri = readFileSync(new URL("../src-tauri/tauri.conf.json", import.meta.url), "utf8");

it("keeps sent-attachment editing in the Tauri workbench WebView UI", () => {
  expect(editor).toContain("onAddAttachments");
  expect(editor).toContain("onRemoveAttachment");
  expect(editor).toContain("移除附件");
  expect(editor).toContain('@tauri-apps/plugin-dialog');
  expect(timeline).toContain("editingAttachments");
  expect(app).toContain("<ConnectedApp");
  expect(tauri).toMatch(/"frontendDist"\s*:\s*"\.\.\/dist"/);
  expect(`${editor}\n${timeline}`).not.toMatch(/@capacitor|invoke\(/);
});

it("records the separate Capacitor mobile chat capability boundary", () => {
  expect(main).toContain("<App />");
  expect(capacitor).toContain('webDir: "dist"');
  expect(mobileEntry).toContain("<MobileChat");
  expect(mobileChat).toContain("setPendingAttachment(null)");
  expect(mobileChat).not.toContain("SentMessageEditor");
});
