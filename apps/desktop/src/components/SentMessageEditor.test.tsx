// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { SentMessageEditor } from "./SentMessageEditor";

let contentHeight: number;
let fieldWidth: number;
let notifyResize: () => void;
const disconnect = vi.fn();
const editorDefaults = {
  attachments: [],
  goalMode: false,
  onAddAttachments: vi.fn(),
  onAttachingChange: vi.fn(),
  onRemoveAttachment: vi.fn(),
  onToggleGoal: vi.fn(),
  onError: vi.fn(),
};

beforeEach(() => {
  contentHeight = 240;
  fieldWidth = 640;
  notifyResize = () => {};
  vi.spyOn(HTMLTextAreaElement.prototype, "scrollHeight", "get").mockImplementation(() => contentHeight);
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(
    () => ({ width: fieldWidth }) as DOMRect,
  );
  vi.stubGlobal("ResizeObserver", class {
    constructor(callback: () => void) { notifyResize = callback; }
    observe() {}
    disconnect = disconnect;
  });
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  disconnect.mockClear();
});

it("opens a wrapped message at its content height with a larger initial editing area", () => {
  const content = "需要在协议里加入协议版本的需求，方便检查完整的输入内容。".repeat(10);
  render(<SentMessageEditor {...editorDefaults} content={content} onChange={vi.fn()} onKeyDown={vi.fn()} />);

  const field = screen.getByRole<HTMLTextAreaElement>("textbox", { name: "修改消息内容" });
  expect(field.value).toBe(content);
  expect(field.rows).toBe(6);
  expect(field.style.height).toBe("240px");
  expect(document.activeElement).toBe(field);
});

it("grows and shrinks with edits without losing content or the current scroll position", () => {
  const onChange = vi.fn();
  render(<SentMessageEditor {...editorDefaults} content="原内容" onChange={onChange} onKeyDown={vi.fn()} />);
  const field = screen.getByRole<HTMLTextAreaElement>("textbox");
  const content = "完整的多行内容\n".repeat(100);
  contentHeight = 1800;
  field.scrollTop = 320;
  fireEvent.change(field, { target: { value: content } });
  expect(field.style.height).toBe("1800px");
  expect(field.scrollTop).toBe(320);
  expect(field.value).toBe(content);
  expect(onChange).toHaveBeenLastCalledWith(content);

  contentHeight = 180;
  fireEvent.change(field, { target: { value: "缩短" } });
  expect(field.style.height).toBe("180px");
  expect(onChange).toHaveBeenLastCalledWith("缩短");
});

it("remeasures wrapping when the conversation width changes and disconnects on close", () => {
  const { unmount } = render(<SentMessageEditor {...editorDefaults} content="自动折行" onChange={vi.fn()} onKeyDown={vi.fn()} />);
  const field = screen.getByRole<HTMLTextAreaElement>("textbox");
  contentHeight = 420;
  fieldWidth = 320;
  act(() => notifyResize());
  expect(field.style.height).toBe("420px");

  contentHeight = 900;
  act(() => notifyResize());
  expect(field.style.height).toBe("420px");
  unmount();
  expect(disconnect).toHaveBeenCalledOnce();
});

it("still sizes on input when ResizeObserver is unavailable", () => {
  vi.stubGlobal("ResizeObserver", undefined);
  render(<SentMessageEditor {...editorDefaults} content="原内容" onChange={vi.fn()} onKeyDown={vi.fn()} />);
  const field = screen.getByRole<HTMLTextAreaElement>("textbox");
  contentHeight = 360;
  fireEvent.change(field, { target: { value: "新内容\n第二行" } });
  expect(field.style.height).toBe("360px");
});

it("uses the same expanded field beside a paste chip and preserves the paste on edits", () => {
  const paste = "文档正文".repeat(300);
  const onChange = vi.fn();
  render(<SentMessageEditor {...editorDefaults} content={`${paste}\n请总结`} onChange={onChange} onKeyDown={vi.fn()} />);
  const field = screen.getByRole<HTMLTextAreaElement>("textbox");
  expect(field.rows).toBe(6);
  expect(field.style.height).toBe("240px");
  fireEvent.change(field, { target: { value: "请检查完整协议\n并说明修改" } });
  expect(onChange).toHaveBeenLastCalledWith(`${paste}\n请检查完整协议\n并说明修改`);

  fireEvent.click(screen.getByRole("button", { name: /移除粘贴内容/ }));
  expect(onChange).toHaveBeenLastCalledWith("请检查完整协议\n并说明修改");
  expect(screen.getByRole("textbox")).toBe(field);
});

it.each([
  { key: "Escape" },
  { key: "Enter", ctrlKey: true },
  { key: "Enter", metaKey: true },
])("preserves keyboard handling for $key", (keys) => {
  const onKeyDown = vi.fn();
  render(<SentMessageEditor {...editorDefaults} content="原内容" onChange={vi.fn()} onKeyDown={onKeyDown} />);
  fireEvent.keyDown(screen.getByRole("textbox"), keys);
  expect(onKeyDown).toHaveBeenCalledOnce();
  expect(onKeyDown.mock.calls[0][0].key).toBe(keys.key);
});
