import { readFileSync } from "node:fs";
import { expect, it } from "vitest";

it("fits the unified search panel inside narrow and short mobile WebViews", () => {
  const css = readFileSync(new URL("./remote.css", import.meta.url), "utf8");
  const media = css.match(/@media \(max-width: 720px\), \(pointer: coarse\) and \(max-height: 520px\) \{([\s\S]*)/);
  expect(media).not.toBeNull();
  const panel = media![1].match(/\.search-panel\s*\{([^}]*)\}/);
  expect(panel).not.toBeNull();
  expect(panel![1]).toContain("width: 100%");
  expect(panel![1]).toContain("max-height: 100%");
  expect(panel![1]).toContain("margin: 0");
});