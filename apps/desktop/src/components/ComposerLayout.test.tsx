// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { COMPOSER_KEYBOARD_HINT } from "../composerInput";
import { ComposerCard } from "./Composer";

let notifyResize!: () => void;
let textareaWidth = 500;

beforeEach(() => {
  textareaWidth = 500;
  notifyResize = () => {};
  vi.stubGlobal(
    "ResizeObserver",
    class {
      constructor(callback: () => void) {
        notifyResize = callback;
      }
      observe() {}
      disconnect() {}
    },
  );
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(
    () => ({ width: textareaWidth }) as DOMRect,
  );
  Object.defineProperty(HTMLTextAreaElement.prototype, "scrollHeight", {
    configurable: true,
    get: () => 48,
  });
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it("recomputes composer height when its width changes during a sidebar drag", () => {
  render(
    <ComposerCard
      busy={false}
      placeholder="消息"
      draftKey="layout"
      onSend={vi.fn()}
    />,
  );
  const textarea = screen.getByRole<HTMLTextAreaElement>("textbox");
  expect(textarea.style.height).toBe("48px");

  Object.defineProperty(textarea, "scrollHeight", {
    configurable: true,
    value: 176,
  });
  textareaWidth = 340;
  notifyResize();

  expect(textarea.style.height).toBe("176px");
});

it("keeps a long draft at the caret without moving the conversation viewport", () => {
  const { container } = render(
    <div data-testid="conversation">
      <ComposerCard busy={false} placeholder="消息" draftKey="scroll-stability" onSend={vi.fn()} />
    </div>,
  );
  const conversation = screen.getByTestId("conversation");
  const textarea = screen.getByRole<HTMLTextAreaElement>("textbox");
  Object.defineProperties(conversation, {
    scrollTop: { configurable: true, writable: true, value: 640 },
  });
  Object.defineProperties(textarea, {
    clientHeight: { configurable: true, value: 200 },
    scrollHeight: { configurable: true, value: 480 },
    scrollTop: { configurable: true, writable: true, value: 280 },
  });

  fireEvent.change(textarea, { target: { value: "a\n".repeat(80), selectionStart: 160 } });

  expect(textarea.scrollTop).toBe(480);
  expect(conversation.scrollTop).toBe(640);
  expect(container.querySelector(".composer-field")?.classList.contains("has-paste")).toBe(false);
});

it("keeps pasted text inline, compact, and vertically centered", () => {
  const conversationCss = readFileSync(resolve(process.cwd(), "src/styles/conversation.css"), "utf8");
  const conversationV2Css = readFileSync(resolve(process.cwd(), "src/styles/conversation-v2.css"), "utf8");
  const composerCss = readFileSync(resolve(process.cwd(), "src/components/Composer.css"), "utf8");
  expect(conversationCss).toMatch(/\.composer-card\s*\{[^}]*padding: 8px 10px 8px;/s);
  expect(conversationCss).toMatch(/\.composer-card textarea,\s*\.composer-field\s*\{[^}]*padding: 4px 4px 6px;/s);
  expect(conversationCss).toMatch(/\.composer-field\s*\{[^}]*align-items: center;[^}]*align-content: flex-start;/s);
  expect(conversationCss).toMatch(/\.composer-field\.has-paste > textarea\s*\{[^}]*flex: 0 1 auto;[^}]*width: max-content;[^}]*min-width: 1ch;[^}]*height: 1\.5em;[^}]*overflow: hidden;/s);
  expect(conversationCss).toMatch(/\.composer-field\.has-paste > textarea\.is-before-paste\s*\{[^}]*flex: 0 0 auto;[^}]*width: max-content;[^}]*min-width: 0;[^}]*max-width: 100%;[^}]*height: 1.5em;[^}]*overflow: hidden;/s);
  expect(conversationCss).toMatch(/\.composer-field\.has-paste\s*\{[^}]*align-items: flex-start;/s);
  expect(conversationCss).toMatch(/\.composer-field\.starts-with-paste\s*\{[^}]*align-items: flex-start;/s);
  expect(conversationCss).toMatch(/\.composer-field:not\(\.has-paste\)\s*\{[^}]*overflow-y: hidden;/s);
  expect(conversationV2Css).toMatch(/\.main \.composer-card\s*\{[^}]*padding: 8px 10px 8px;/s);
  expect(conversationV2Css).toMatch(/\.main \.composer-card textarea,\s*\.main \.composer-field\s*\{[^}]*padding: 5px 6px;/s);
  expect(composerCss).toMatch(/\.composer-outer \.composer-field\s*\{[^}]*padding: 4px 2px 10px;/s);
});

it("keeps large attachment drafts vertically scrollable without hiding the input controls", () => {
  const composerSource = readFileSync(resolve(process.cwd(), "src/components/Composer.tsx"), "utf8");
  const conversationCss = readFileSync(resolve(process.cwd(), "src/styles/conversation.css"), "utf8");
  expect(composerSource).toContain('className="attach-row composer-attachment-scroll"');
  expect(composerSource).toContain('role="region"');
  expect(composerSource).toContain("tabIndex={0}");
  expect(conversationCss).toMatch(/\.composer-attachment-scroll\s*\{[^}]*max-height:\s*min\(320px, 38dvh\);[^}]*overflow-y:\s*auto;[^}]*overscroll-behavior:\s*contain;[^}]*touch-action:\s*pan-y;/s);
});

it("keeps timeline activity compact while preserving separation between entries", () => {
  const conversationV2Css = readFileSync(resolve(process.cwd(), "src/styles/conversation-v2.css"), "utf8");
  expect(conversationV2Css).toMatch(/\.timeline-turn\s*\{[^}]*gap: 8px;/s);
});

it("avoids trailing thinking whitespace while keeping answers and folded activity separated", () => {
  const thinkingCss = readFileSync(resolve(process.cwd(), "src/components/DeepThinking.css"), "utf8");
  const processCss = readFileSync(resolve(process.cwd(), "src/components/CompletedProcess.css"), "utf8");
  expect(thinkingCss).toMatch(/\.deep-thinking\s*\{[^}]*margin: 0;/s);
  expect(thinkingCss).toMatch(/\.deep-thinking \+ \.md:not\(:empty\)\s*\{[^}]*margin-top: 12px;/s);
  expect(thinkingCss).toMatch(/\.deep-thinking-toggle\s*\{[^}]*min-height: 28px;/s);
  expect(processCss).toMatch(/\.completed-process-body\s*\{[^}]*gap: 8px;/s);
});

it("keeps a single scroll owner on phones so the composer shows one scrollbar", () => {
  const composerCss = readFileSync(resolve(process.cwd(), "src/components/Composer.css"), "utf8");
  // Clamping the textarea and its wrapper together stacks two scrollbars.
  expect(composerCss).not.toMatch(/\.composer-card textarea,\s*\.composer-card \.composer-field\s*\{/);
  expect(composerCss).toMatch(/\.composer-card textarea\s*\{[^}]*max-height: min\(200px, 28dvh[^}]*overflow-y: auto;/s);
  expect(composerCss).toMatch(/\.composer-card \.composer-field\s*\{[^}]*max-height: none;[^}]*overflow-y: hidden;/s);
  expect(composerCss).toMatch(/\.composer-card \.composer-field\.has-paste\s*\{[^}]*overflow-y: auto;/s);
});

it("keeps the keyboard hint beside the right-aligned send controls", () => {
  const { container } = render(
    <ComposerCard
      busy={false}
      placeholder="消息"
      draftKey="controls"
      onSend={vi.fn()}
    />,
  );
  const hint = screen.getByText(COMPOSER_KEYBOARD_HINT);
  const controls = container.querySelector(".composer-submit-buttons");
  const sendButton = screen.getByRole("button", { name: "发送消息" });
  expect(controls?.contains(hint)).toBe(true);
  expect(controls?.contains(sendButton)).toBe(true);
  expect(hint.compareDocumentPosition(sendButton) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
});

it("toggles goal mode and sends the next message as a goal", async () => {
  const onSend = vi.fn().mockResolvedValue(true);
  render(
    <ComposerCard
      busy={false}
      placeholder="消息"
      draftKey="goal-action"
      permissionSlot={<button type="button">替我审批</button>}
      allowGoal
      onSend={onSend}
    />,
  );

  const permission = screen.getByRole("button", { name: "替我审批" });
  const plus = screen.getByRole("button", { name: "更多输入方式" });
  // The visible row stays minimal: "+" comes first, the goal toggle lives in its panel.
  expect(plus.compareDocumentPosition(permission) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  fireEvent.click(plus);
  const goal = screen.getByRole("button", { name: "目标" });
  expect(goal.closest(".composer-plus-panel")).not.toBeNull();
  fireEvent.click(goal);
  expect(goal.getAttribute("aria-pressed")).toBe("true");
  expect(screen.getByText("目标", { selector: ".composer-goal-prefix" })).toBeTruthy();

  fireEvent.change(screen.getByRole("textbox", { name: "消息" }), {
    target: { value: "整理发布说明" },
  });
  fireEvent.click(screen.getByRole("button", { name: "发送消息" }));

  await vi.waitFor(() => expect(onSend).toHaveBeenCalledWith("整理发布说明", [], true));
  await vi.waitFor(() => expect(goal.getAttribute("aria-pressed")).toBe("false"));
});

it("keeps secondary inputs behind the + menu and closes it with Escape", () => {
  render(<ComposerCard busy={false} placeholder="消息" draftKey="plus-menu" allowGoal onSend={vi.fn(async () => true)} />);
  const plus = screen.getByRole("button", { name: "更多输入方式" });
  expect(plus.getAttribute("aria-expanded")).toBe("false");
  expect(screen.queryByRole("button", { name: "目标" })).toBeNull();

  fireEvent.click(plus);
  expect(plus.getAttribute("aria-expanded")).toBe("true");
  expect(screen.getByRole("button", { name: "目标" })).toBeTruthy();

  fireEvent.click(screen.getByRole("button", { name: /命令与技能/ }));
  expect((screen.getByRole("textbox", { name: "消息" }) as HTMLTextAreaElement).value).toBe("/");

  fireEvent.click(plus);
  fireEvent.keyDown(document.activeElement ?? document.body, { key: "Escape" });
  expect(plus.getAttribute("aria-expanded")).toBe("false");
  expect(document.activeElement).toBe(plus);
});
