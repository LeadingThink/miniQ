// @vitest-environment jsdom
import { afterEach, expect, it } from "vitest";
import { pickComposerTarget, type ComposerTarget } from "./composerTarget";

afterEach(() => document.body.replaceChildren());

function target(left: number, right: number): ComposerTarget {
  const input = document.createElement("textarea");
  const dropTarget = document.createElement("section");
  document.body.append(input, dropTarget);
  Object.defineProperty(dropTarget, "getBoundingClientRect", {
    value: () => ({ left, top: 0, right, bottom: 120, width: right - left, height: 120 }),
  });
  return { input: { current: input }, dropTarget: { current: dropTarget } };
}

it("prefers the visible drop surface under the native pointer", () => {
  const left = target(0, 300);
  const right = target(300, 600);
  expect(pickComposerTarget([left, right], { x: 450, y: 80 })).toBe(right);
});

it("falls back to the focused composer when the native event has no position", () => {
  const first = target(0, 300);
  const second = target(300, 600);
  second.input.current!.focus();
  expect(pickComposerTarget([first, second])).toBe(second);
});
