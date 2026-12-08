// @vitest-environment jsdom
import { cleanup, fireEvent, render } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { createRef } from "react";
import { SessionModelSurface } from "./SessionModelSurface";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

function bounds(left: number, top: number, width: number, height: number): DOMRect {
  return { left, top, right: left + width, bottom: top + height, width, height, x: left, y: top, toJSON: () => ({}) };
}

it("keeps the desktop model picker outside the native browser surface", () => {
  vi.stubGlobal("innerWidth", 1200);
  const browser = document.createElement("div");
  browser.className = "browser-panel";
  const surface = document.createElement("div");
  surface.className = "browser-surface";
  vi.spyOn(surface, "getBoundingClientRect").mockReturnValue(bounds(630, 170, 570, 730));
  browser.append(surface);
  document.body.append(browser);

  const trigger = document.createElement("button");
  vi.spyOn(trigger, "getBoundingClientRect").mockReturnValue(bounds(383, 720, 120, 24));
  const triggerRef = createRef<HTMLButtonElement>();
  triggerRef.current = trigger;

  render(
    <SessionModelSurface mobile={false} trigger={triggerRef} onClose={() => undefined}>
      <div className="session-model-popover">Models</div>
    </SessionModelSurface>,
  );

  const portal = document.querySelector<HTMLElement>(".session-model-surface-portal");
  expect(portal?.style.left).toBe("16px");
  expect(portal?.style.width).toBe("598px");
  expect(Number.parseFloat(portal!.style.left) + Number.parseFloat(portal!.style.width)).toBeLessThan(630);
  browser.remove();
});

it.each([
  { viewport: 1200, width: 645, left: 539 },
  { viewport: 800, width: 645, left: 139 },
  { viewport: 660, width: 628, left: 16 },
])("expands model names within a $viewport px viewport", ({ viewport, width, left }) => {
  vi.stubGlobal("innerWidth", viewport);
  const trigger = document.createElement("button");
  vi.spyOn(trigger, "getBoundingClientRect").mockReturnValue(bounds(viewport - 160, 720, 120, 24));
  const triggerRef = createRef<HTMLButtonElement>();
  triggerRef.current = trigger;

  render(
    <SessionModelSurface mobile={false} trigger={triggerRef} onClose={() => undefined}>
      <div className="session-model-popover">Models</div>
    </SessionModelSurface>,
  );

  const portal = document.querySelector<HTMLElement>(".session-model-surface-portal");
  expect(portal?.style.width).toBe(`${width}px`);
  expect(portal?.style.left).toBe(`${left}px`);
  expect(left + width).toBeLessThanOrEqual(viewport - 16);
});

it.each([
  { viewport: 1440, boundary: 1440 },
  { viewport: 900, boundary: 900 },
  { viewport: 1200, boundary: 630 },
])("fits both menu levels before the native browser at $boundary px", ({ viewport, boundary }) => {
  vi.stubGlobal("innerWidth", viewport);
  const browser = document.createElement("div");
  browser.className = "browser-panel";
  const surface = document.createElement("div");
  surface.className = "browser-surface";
  vi.spyOn(surface, "getBoundingClientRect").mockReturnValue(bounds(boundary, 170, viewport - boundary, 730));
  browser.append(surface);
  document.body.append(browser);
  const trigger = document.createElement("button");
  vi.spyOn(trigger, "getBoundingClientRect").mockReturnValue(bounds(boundary - 140, 720, 120, 24));
  const triggerRef = createRef<HTMLButtonElement>();
  triggerRef.current = trigger;
  const view = render(
    <SessionModelSurface mobile={false} desktopWidth={320} trigger={triggerRef} onClose={() => undefined}>
      <div>第一级</div>
    </SessionModelSurface>,
  );
  const portal = document.querySelector<HTMLElement>(".session-model-surface-portal")!;
  expect(portal.style.width).toBe("320px");
  view.rerender(
    <SessionModelSurface mobile={false} desktopWidth={973} trigger={triggerRef} onClose={() => undefined}>
      <div>第一级和第二级</div>
    </SessionModelSurface>,
  );
  expect(portal.style.width).toBe(`${Math.min(973, boundary - 32)}px`);
  expect(Number.parseFloat(portal.style.left) + Number.parseFloat(portal.style.width)).toBeLessThanOrEqual(
    boundary - 16,
  );
  browser.remove();
});

it.each([
  { height: 800, triggerTop: 480, placement: "below" as const, below: false, available: 454 },
  { height: 1000, triggerTop: 600, placement: "below" as const, below: false, available: 574 },
  { height: 900, triggerTop: 80, placement: "below" as const, below: true, available: 770 },
  { height: 900, triggerTop: 80, placement: "above" as const, below: true, available: 770 },
  { height: 600, triggerTop: 300, placement: "below" as const, below: false, available: 274 },
])("uses the roomier side for a $placement picker at $triggerTop in a $height px window", ({
  height, triggerTop, placement, below, available,
}) => {
  vi.stubGlobal("innerHeight", height);
  const trigger = document.createElement("button");
  vi.spyOn(trigger, "getBoundingClientRect").mockReturnValue(bounds(300, triggerTop, 120, 24));
  const triggerRef = createRef<HTMLButtonElement>();
  triggerRef.current = trigger;
  render(
    <SessionModelSurface mobile={false} trigger={triggerRef} placement={placement} onClose={() => undefined}>
      <div className="session-model-popover">Models</div>
    </SessionModelSurface>,
  );
  const portal = document.querySelector<HTMLElement>(".session-model-surface-portal")!;
  expect(portal.style.getPropertyValue("--model-picker-max-height")).toBe(`${available}px`);
  expect(portal.style.top).toBe(`${below ? triggerTop + 34 : triggerTop - 10}px`);
  expect(portal.style.transform).toBe(below ? "" : "translateY(-100%)");
  const panelHeight = Math.min(520, available);
  const panelTop = Number.parseFloat(portal.style.top) - (below ? 0 : panelHeight);
  expect(panelTop).toBeGreaterThanOrEqual(16);
  expect(panelTop + panelHeight).toBeLessThanOrEqual(height - 16);
});

it("updates the model list height and direction after scrolling or resizing", () => {
  vi.stubGlobal("innerHeight", 900);
  const trigger = document.createElement("button");
  const measure = vi.spyOn(trigger, "getBoundingClientRect").mockReturnValue(bounds(300, 80, 120, 24));
  const triggerRef = createRef<HTMLButtonElement>();
  triggerRef.current = trigger;
  render(
    <SessionModelSurface mobile={false} trigger={triggerRef} placement="below" onClose={() => undefined}>
      <div className="session-model-popover">Models</div>
    </SessionModelSurface>,
  );
  const portal = document.querySelector<HTMLElement>(".session-model-surface-portal")!;
  expect(portal.style.transform).toBe("");
  measure.mockReturnValue(bounds(300, 600, 120, 24));
  fireEvent.scroll(window);
  expect(portal.style.transform).toBe("translateY(-100%)");
  expect(portal.style.getPropertyValue("--model-picker-max-height")).toBe("574px");
  vi.stubGlobal("innerHeight", 1400);
  fireEvent.resize(window);
  expect(portal.style.transform).toBe("");
  expect(portal.style.getPropertyValue("--model-picker-max-height")).toBe("750px");
});
