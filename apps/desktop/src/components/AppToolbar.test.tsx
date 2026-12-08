// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { AppToolbar } from "./AppToolbar";

afterEach(() => { cleanup(); document.head.innerHTML = ""; });

it.each([true, false])("keeps the sidebar hint and toggle accessible when collapsed=%s", (collapsed) => {
  const toggle = vi.fn();
  render(<AppToolbar sidebarCollapsed={collapsed} onToggleSidebar={toggle} title="会话" actions={null} />);
  const label = collapsed ? "显示侧栏" : "隐藏侧栏";
  const button = screen.getByRole("button", { name: label });
  expect(button.dataset.tooltip).toBe(`${label}（⌘/Ctrl+B）`);
  fireEvent.click(button);
  expect(toggle).toHaveBeenCalledOnce();
});

it("keeps the left-edge sidebar hint inside the toolbar without changing right-edge hints", () => {
  const css = readFileSync(resolve("src/styles/conversation.css"), "utf8");
  const style = document.createElement("style");
  style.textContent = css;
  document.head.append(style);
  const rule = [...style.sheet!.cssRules].find((item) => item instanceof CSSStyleRule
    && item.selectorText === ".app-toolbar-sidebar[data-tooltip]::after") as CSSStyleRule | undefined;
  expect(rule).toBeDefined();
  expect(rule?.style.left).toBe("0px");
  expect(rule?.style.right).toBe("auto");
  expect(rule?.style.maxWidth).toContain("100cqw");
  const actionRule = [...style.sheet!.cssRules].find((item) => item instanceof CSSStyleRule
    && item.selectorText === ".statusbar-icon-button[data-tooltip]::after") as CSSStyleRule;
  expect(actionRule.style.right).toBe("0px");
  expect(css).toContain("[data-tooltip]:focus-visible::after");
});
