// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { resetSeasonalTouchesCache, setSeasonalTouchesEnabled } from "../seasonalTouches";
import { NewYearComposerScene } from "./NewYearComposerScene";
import { NewYearLogoHat } from "./NewYearLogoHat";

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date(2026, 11, 29, 16, 30));
  localStorage.clear();
  resetSeasonalTouchesCache();
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  localStorage.clear();
  resetSeasonalTouchesCache();
});

it("renders the New Year diorama during the holiday window and hides when disabled", () => {
  const { container } = render(<NewYearComposerScene />);
  expect(container.querySelector(".new-year-scene")).toBeTruthy();
  const badge = screen.getByRole("button", { name: "2027 元旦快乐，点击燃放烟花" });
  fireEvent.click(badge);
  act(() => setSeasonalTouchesEnabled(false));
  expect(container.querySelector(".new-year-scene")).toBeNull();
});

it("renders nothing outside the New Year holiday window", () => {
  vi.setSystemTime(new Date(2027, 4, 15));
  const { container } = render(<NewYearComposerScene />);
  expect(container.querySelector(".new-year-scene")).toBeNull();
});

it("places the 2027 lamb hat on the miniQ logo during the holiday window and respects the toggle", () => {
  const { container } = render(<NewYearLogoHat />);
  const hat = container.querySelector<HTMLImageElement>(".new-year-logo-hat");
  expect(hat?.getAttribute("src")).toBe("./holiday/lamb-hat-corner.png");
  act(() => setSeasonalTouchesEnabled(false));
  expect(container.querySelector(".new-year-logo-hat")).toBeNull();
});
