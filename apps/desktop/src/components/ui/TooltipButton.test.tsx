// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { TooltipButton } from "./TooltipButton";

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

function hover(button: HTMLElement, pointerType = "mouse") {
  fireEvent.pointerEnter(button.parentElement!, { pointerType });
}

it("renders a visible, accessible hint outside a clipped message container", () => {
  const { container } = render(
    <div style={{ overflow: "hidden" }}>
      <TooltipButton title="创建聊天分支" aria-label="分支">图标</TooltipButton>
    </div>,
  );
  const button = screen.getByRole("button", { name: "分支" });
  expect(button.hasAttribute("title")).toBe(false);
  expect(screen.queryByRole("tooltip")).toBeNull();
  hover(button);
  const tooltip = screen.getByRole("tooltip");
  expect(tooltip.textContent).toBe("创建聊天分支");
  expect(tooltip.parentElement).toBe(document.body);
  expect(container.contains(tooltip)).toBe(false);
  expect(tooltip.style.visibility).toBe("visible");
  expect(button.getAttribute("aria-describedby")).toBe(tooltip.id);
  fireEvent.pointerLeave(button.parentElement!);
  expect(screen.queryByRole("tooltip")).toBeNull();
  expect(button.hasAttribute("aria-describedby")).toBe(false);
});

it("shows the reason for a disabled action without enabling it", () => {
  const onClick = vi.fn();
  render(<TooltipButton title="本轮完成后可分支" disabled onClick={onClick}>分支</TooltipButton>);
  const button = screen.getByRole("button", { name: "分支" });
  hover(button);
  expect(screen.getByRole("tooltip").textContent).toBe("本轮完成后可分支");
  fireEvent.click(button);
  expect(onClick).not.toHaveBeenCalled();
  expect((button as HTMLButtonElement).disabled).toBe(true);
});

it("supports keyboard focus, Escape dismissal, and blur", () => {
  render(<TooltipButton title="重新生成">重试</TooltipButton>);
  const button = screen.getByRole("button", { name: "重试" });
  act(() => button.focus());
  expect(screen.getByRole("tooltip").textContent).toBe("重新生成");
  fireEvent.keyDown(button, { key: "Escape" });
  expect(screen.queryByRole("tooltip")).toBeNull();
  expect(document.activeElement).toBe(button);
  act(() => button.blur());
  act(() => button.focus());
  expect(screen.getByRole("tooltip")).toBeTruthy();
  act(() => button.blur());
  expect(screen.queryByRole("tooltip")).toBeNull();
});

it("preserves button refs, descriptions, clicks, and updated status text", () => {
  const ref = { current: null as HTMLButtonElement | null };
  const onClick = vi.fn();
  const { rerender, unmount } = render(
    <TooltipButton ref={ref} title="复制消息" aria-describedby="help" onClick={onClick}>复制</TooltipButton>,
  );
  const button = screen.getByRole("button", { name: "复制" });
  expect(ref.current).toBe(button);
  hover(button);
  expect(button.getAttribute("aria-describedby")).toBe(`help ${screen.getByRole("tooltip").id}`);
  rerender(<TooltipButton ref={ref} title="已复制" aria-describedby="help" onClick={onClick}>复制</TooltipButton>);
  expect(screen.getByRole("tooltip").textContent).toBe("已复制");
  fireEvent.click(button);
  expect(onClick).toHaveBeenCalledOnce();
  expect(screen.queryByRole("tooltip")).toBeNull();
  expect(button.getAttribute("aria-describedby")).toBe("help");
  hover(button);
  unmount();
  expect(screen.queryByRole("tooltip")).toBeNull();
  expect(ref.current).toBeNull();
});

it("does not leave a hover hint after touch or pointer cancellation", () => {
  // jsdom does not implement PointerEvent's pointerType.
  class TestPointerEvent extends MouseEvent {
    pointerType: string;
    constructor(type: string, init: PointerEventInit = {}) {
      super(type, init);
      this.pointerType = init.pointerType ?? "mouse";
    }
  }
  vi.stubGlobal("PointerEvent", TestPointerEvent);
  render(<TooltipButton title="朗读消息">朗读</TooltipButton>);
  const button = screen.getByRole("button", { name: "朗读" });
  hover(button, "touch");
  expect(screen.queryByRole("tooltip")).toBeNull();
  hover(button);
  expect(screen.getByRole("tooltip")).toBeTruthy();
  fireEvent.pointerCancel(button.parentElement!);
  expect(screen.queryByRole("tooltip")).toBeNull();
});

it("keeps the hint inside the viewport and tracks scroll and resize", () => {
  const { unmount } = render(<TooltipButton title="第二意见：让另一模型检查">检查</TooltipButton>);
  const button = screen.getByRole("button", { name: "检查" });
  let left = 980;
  let top = 100;
  vi.spyOn(button.parentElement!, "getBoundingClientRect").mockImplementation(() => (
    { left, top, bottom: top + 28 } as DOMRect
  ));
  vi.spyOn(HTMLElement.prototype, "offsetWidth", "get").mockReturnValue(200);
  vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(30);
  hover(button);
  const tooltip = screen.getByRole("tooltip");
  expect(tooltip.style.left).toBe(`${window.innerWidth - 208}px`);
  expect(tooltip.style.top).toBe("62px");
  left = 20;
  top = 10;
  fireEvent.scroll(window);
  expect(tooltip.style.left).toBe("20px");
  expect(tooltip.style.top).toBe("46px");
  left = 40;
  fireEvent.resize(window);
  expect(tooltip.style.left).toBe("40px");
  unmount();
  fireEvent.scroll(window);
  expect(screen.queryByRole("tooltip")).toBeNull();
});
