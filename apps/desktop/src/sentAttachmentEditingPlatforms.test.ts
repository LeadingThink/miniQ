import { readFileSync } from "node:fs";
import { expect, it } from "vitest";

const editor = readFileSync(new URL("./components/SentMessageEditor.tsx", import.meta.url), "utf8");
const timeline = readFileSync(new URL("./components/TimelineEntries.tsx", import.meta.url), "utf8");
const conversationStyles = readFileSync(new URL("./styles/conversation.css", import.meta.url), "utf8");
const experienceStyles = readFileSync(new URL("./styles/experience.css", import.meta.url), "utf8");
const app = readFileSync(new URL("./App.tsx", import.meta.url), "utf8");
const main = readFileSync(new URL("./main.tsx", import.meta.url), "utf8");
const mobileEntry = readFileSync(new URL("./components/MobileEntry.tsx", import.meta.url), "utf8");
const mobileChat = readFileSync(new URL("./components/MobileChat.tsx", import.meta.url), "utf8");
const capacitor = readFileSync(new URL("../capacitor.config.ts", import.meta.url), "utf8");
const tauri = readFileSync(new URL("../src-tauri/tauri.conf.json", import.meta.url), "utf8");

it("keeps sent-attachment editing in the Tauri workbench WebView UI", () => {
  expect(editor).toContain("onAddAttachments");
  expect(editor).toContain("clipboardFiles");
  expect(editor).toContain("savePastedFile");
  expect(editor).toContain("uploadRemoteFile");
  expect(editor).toContain("onAttachingChange");
  expect(editor).toContain("onRemoveAttachment");
  expect(editor).toContain("移除附件");
  expect(editor).toContain('@tauri-apps/plugin-dialog');
  expect(timeline).toContain("editingAttachments");
  expect(app).toContain("<ConnectedApp");
  expect(tauri).toMatch(/"frontendDist"\s*:\s*"\.\.\/dist"/);
  expect(`${editor}\n${timeline}`).not.toMatch(/@capacitor|invoke\(/);
});

it("keeps many sent-message attachments in a compact scroll strip above the editor", () => {
  expect(editor).toContain("编辑消息附件，共");
  expect(editor).toContain('className="message-edit-host"');
  expect(conversationStyles).toMatch(/\.message-edit-attachments\s*\{[^}]*display:\s*flex;[^}]*flex-wrap:\s*nowrap;[^}]*overflow-x:\s*auto;[^}]*overflow-y:\s*hidden;/s);
  expect(conversationStyles).toMatch(/\.message-edit-attachment\s*\{[^}]*flex:\s*0 0 96px;[^}]*width:\s*96px;[^}]*height:\s*72px;[^}]*overflow:\s*hidden;/s);
  expect(conversationStyles).toMatch(/\.message-edit-attachment > \.attach-remove\s*\{[^}]*position:\s*absolute;[^}]*top:\s*4px;[^}]*right:\s*4px;/s);
  expect(experienceStyles).toMatch(/\.message-edit-host\s*\{[^}]*min-width:\s*0;[^}]*max-width:\s*100%;/s);
  expect(experienceStyles).toMatch(/\.message-edit-input\s*\{[^}]*min-height:\s*3\.4em;/s);
});

it("records the separate Capacitor mobile chat capability boundary", () => {
  expect(main).toContain("<App />");
  expect(capacitor).toContain('webDir: "dist"');
  expect(mobileEntry).toContain("<MobileChat");
  expect(mobileChat).toContain("setPendingAttachment(null)");
  expect(mobileChat).not.toContain("SentMessageEditor");
});
