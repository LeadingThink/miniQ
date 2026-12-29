// @vitest-environment jsdom
import { afterEach, beforeEach, expect, it } from "vitest";
import {
  activeHoliday,
  getSeasonalTouchesEnabled,
  resetSeasonalTouchesCache,
  setSeasonalTouchesEnabled,
} from "./seasonalTouches";

beforeEach(() => {
  localStorage.clear();
  resetSeasonalTouchesCache();
});
afterEach(() => {
  localStorage.clear();
  resetSeasonalTouchesCache();
});

it("enables the New Year diorama from Dec 28 through Jan 7 with the upcoming year", () => {
  expect(activeHoliday(new Date(2026, 11, 27))).toBeNull();
  expect(activeHoliday(new Date(2026, 11, 28))).toEqual({ id: "new-year", year: 2027, label: "2027 元旦快乐" });
  expect(activeHoliday(new Date(2026, 11, 31))).toEqual({ id: "new-year", year: 2027, label: "2027 元旦快乐" });
  expect(activeHoliday(new Date(2027, 0, 1))).toEqual({ id: "new-year", year: 2027, label: "2027 元旦快乐" });
  expect(activeHoliday(new Date(2027, 0, 7))).toEqual({ id: "new-year", year: 2027, label: "2027 元旦快乐" });
  expect(activeHoliday(new Date(2027, 0, 8))).toBeNull();
});

it("defaults seasonal touches to enabled and persists user toggle changes", () => {
  expect(getSeasonalTouchesEnabled()).toBe(true);
  setSeasonalTouchesEnabled(false);
  expect(getSeasonalTouchesEnabled()).toBe(false);
  resetSeasonalTouchesCache();
  expect(getSeasonalTouchesEnabled()).toBe(false);
  setSeasonalTouchesEnabled(true);
  expect(getSeasonalTouchesEnabled()).toBe(true);
});
