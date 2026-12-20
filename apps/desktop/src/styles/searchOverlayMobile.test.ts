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

it("reserves space for the message snippet and keeps the project and time on one line", () => {
  const css = readFileSync(new URL("./pages.css", import.meta.url), "utf8");
  const meta = css.match(/\.search-result:is\(\.session, \.content\) \.search-result-meta\s*\{([^}]*)\}/);
  expect(meta?.[1]).toContain("max-width: 45%");
  expect(meta?.[1]).toContain("grid-template-columns: minmax(0, 1fr) auto auto");
  expect(meta?.[1]).toContain("min-width: 0");
  expect(meta?.[1]).toContain("overflow: hidden");
  expect(css).toMatch(/\.search-result-project[^{]*\{[^}]*text-overflow: ellipsis/);
  expect(css).toMatch(/\.search-result-title > span:first-child\s*\{[^}]*max-width: 60%/);
});

it("gives mobile content results a wider metadata column", () => {
  const css = readFileSync(new URL("./remote.css", import.meta.url), "utf8");
  const media = css.match(/@media \(max-width: 720px\), \(pointer: coarse\) and \(max-height: 520px\) \{([\s\S]*)/);
  expect(media?.[1]).toMatch(/\.search-result\.content \.search-result-meta\s*\{[^}]*max-width: 48%/);
});
