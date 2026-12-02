import { readFileSync } from "node:fs";
import { expect, it } from "vitest";

const advancedSettings = readFileSync(new URL("./components/AdvancedSettings.tsx", import.meta.url), "utf8");
const questionCard = readFileSync(new URL("./components/QuestionCard.tsx", import.meta.url), "utf8");
const settings = readFileSync(new URL("./components/Settings.tsx", import.meta.url), "utf8");
const timeline = readFileSync(new URL("./components/TimelineEntries.tsx", import.meta.url), "utf8");
const mobileEntry = readFileSync(new URL("./components/MobileEntry.tsx", import.meta.url), "utf8");
const capacitor = readFileSync(new URL("../capacitor.config.ts", import.meta.url), "utf8");
const tauri = readFileSync(new URL("../src-tauri/tauri.conf.json", import.meta.url), "utf8");

it("keeps configurable question timeouts in the shared desktop WebView RPC flow", () => {
  expect(settings).toContain("<AdvancedSettings");
  expect(timeline).toContain("<QuestionCard");
  expect(advancedSettings).toContain("questionPreferences: { autoContinueEnabled, questionTimeoutMinutes }");
  expect(questionCard).toContain("question.autoContinueAfterSeconds");
  expect(`${advancedSettings}\n${questionCard}`).not.toMatch(/@tauri-apps|@capacitor|invoke\(/);
  expect(tauri).toMatch(/"frontendDist"\s*:\s*"\.\.\/dist"/);
});

it("records the separate Capacitor mobile entry capability boundary", () => {
  expect(capacitor).toContain('webDir: "dist"');
  expect(mobileEntry).toContain("<MobileChat");
  expect(mobileEntry).not.toContain("AdvancedSettings");
  expect(mobileEntry).not.toContain("QuestionCard");
});