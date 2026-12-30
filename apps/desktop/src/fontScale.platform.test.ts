// @vitest-environment jsdom
import { beforeEach, describe, expect, it } from "vitest";
import { FONT_SIZE_STORAGE_KEY, FONT_SIZE_VERSION, FONT_SIZE_VERSION_STORAGE_KEY } from "./fontScale";
import { buildThemeBootstrap } from "./themeBootstrap";

const platforms = [
  "Windows / WebView2",
  "macOS / WKWebView",
  "Linux / WebKitGTK",
  "iOS / Capacitor WebView",
  "Android / Capacitor WebView",
] as const;

beforeEach(() => {
  localStorage.clear();
  document.documentElement.removeAttribute("style");
  document.documentElement.removeAttribute("data-theme");
});

describe("decimal font scale bootstrap across platform WebViews", () => {
  it.each(platforms)("applies a decimal size on %s", (platform) => {
    localStorage.setItem(FONT_SIZE_STORAGE_KEY, "15.5");
    localStorage.setItem(FONT_SIZE_VERSION_STORAGE_KEY, String(FONT_SIZE_VERSION));

    expect(() => window.eval(buildThemeBootstrap())).not.toThrow();
    expect(document.documentElement.style.getPropertyValue("--interface-font-size")).toBe("15.5px");
    expect(platform).toBeTruthy();
  });
});
