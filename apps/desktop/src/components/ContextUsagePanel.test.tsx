// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import type { ContextUsage } from "../contextUsage";
import { ContextUsagePanel } from "./ContextUsagePanel";

afterEach(cleanup);

function renderUsage(recentRequest: ContextUsage["recentRequest"]) {
  render(<ContextUsagePanel usage={{
    estimatedTokens: 1_200,
    contextWindowTokens: 8_000,
    autoCompactTokens: 6_400,
    percentUsed: 15,
    lastRequestTokens: 1_100,
    recentRequest,
  }} loading={false} error={null} onRefresh={() => undefined} onClose={() => undefined} />);
}

const cacheMeter = { name: "最近请求缓存命中率" };

function valueFor(label: string) {
  return screen.getByText(label).nextElementSibling?.textContent;
}

it("shows cached tokens as a fraction of actual input in a separate meter", () => {
  renderUsage({ actualInputTokens: 3_000, cachedInputTokens: 1_250 });

  expect(valueFor("模型接口实际输入")).toBe("3,000");
  expect(valueFor("缓存命中输入")).toBe("1,250 tokens");
  expect(valueFor("缓存命中率")).toBe("41.7%");
  const cache = screen.getByRole("meter", cacheMeter);
  expect(cache.getAttribute("aria-valuetext")).toBe("41.7%");
  expect(parseFloat(cache.querySelector("span")!.style.width)).toBeCloseTo(41.67);
  const context = screen.getByRole("meter", { name: "估算上下文占比" });
  expect(context.getAttribute("aria-valuenow")).toBe("15");
  expect(context.querySelector("span")?.style.width).toBe("15%");
});

it("shows explicit zero cached tokens as a zero hit rate", () => {
  renderUsage({ actualInputTokens: 3_000, cachedInputTokens: 0 });

  expect(valueFor("缓存命中输入")).toBe("0 tokens");
  expect(valueFor("缓存命中率")).toBe("0%");
  expect(screen.getByRole("meter", cacheMeter).getAttribute("aria-valuenow")).toBe("0");
});

it.each([{}, { cachedInputTokens: null }])("keeps unreported cache counts unknown (%j)", (cache) => {
  renderUsage({ actualInputTokens: 3_000, ...cache });

  expect(valueFor("缓存命中输入")).toBe("未报告");
  expect(valueFor("缓存命中率")).toBe("未知");
  expect(screen.queryByRole("meter", cacheMeter)).toBeNull();
});

it.each([null, 0])("shows the cache count without inventing a hit rate when actual input is %s", (actualInputTokens) => {
  renderUsage({ actualInputTokens, cachedInputTokens: 0 });

  expect(valueFor("缓存命中输入")).toBe("0 tokens");
  expect(valueFor("缓存命中率")).toBe("未知");
  expect(screen.queryByRole("meter", cacheMeter)).toBeNull();
});
