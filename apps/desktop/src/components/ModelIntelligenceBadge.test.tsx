// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { openExternalUrl } from "../externalLinks";
import { ModelIntelligenceBadge } from "./ModelIntelligenceBadge";

afterEach(cleanup);
vi.mock("../externalLinks", () => ({ openExternalUrl: vi.fn().mockResolvedValue(undefined) }));

it("opens the exact AA model page without selecting the parent model", async () => {
  const select = vi.fn();
  render(<div onClick={select}><ModelIntelligenceBadge metric={{ score: 49, version: "v5", description: null, indexId: "claude-fable-5-1" }} status="ready" /></div>);
  const link = screen.getByRole("link");
  expect(link.getAttribute("href")).toBe("https://artificialanalysis.ai/zh/models/claude-fable-5-1");
  fireEvent.click(link);
  await waitFor(() => expect(openExternalUrl).toHaveBeenCalledWith(link.getAttribute("href")));
  expect(select).not.toHaveBeenCalled();
});

it.each([undefined, "", "../bad", "https://evil.example"])("does not invent a link for invalid index ID %s", (indexId) => {
  render(<ModelIntelligenceBadge metric={{ score: 49, version: null, description: null, indexId }} status="ready" />);
  expect(screen.queryByRole("link")).toBeNull();
});
it("keeps link keyboard events out of model navigation", () => {
  const navigate = vi.fn();
  render(<div onKeyDown={navigate}><ModelIntelligenceBadge metric={{ score: 49, version: null, description: null, indexId: "model" }} status="ready" /></div>);
  for (const key of ["Enter", " ", "ArrowDown"]) fireEvent.keyDown(screen.getByRole("link"), { key });
  expect(navigate).not.toHaveBeenCalled();
});

it("reports an opener failure and allows retry", async () => {
  vi.mocked(openExternalUrl).mockRejectedValueOnce(new Error("unavailable"));
  render(<ModelIntelligenceBadge metric={{ score: 49, version: null, description: null, indexId: "model" }} status="ready" />);
  fireEvent.click(screen.getByRole("link"));
  expect(await screen.findByRole("alert")).toBeTruthy();
  fireEvent.click(screen.getByRole("link"));
  await waitFor(() => expect(screen.queryByRole("alert")).toBeNull());
});

it("matches the compact AA badge and preserves the full version in its tooltip", () => {
  render(<ModelIntelligenceBadge metric={{ score: 49, version: "v5.0.2", description: "强生产级" }} status="ready" />);
  expect(screen.getByText("智能分 49 · AA v5").title).toBe("强生产级 · AA Intelligence Index v5.0.2 · 分数以官网为准");
});
it("matches the reference tooltip with description, full index version, update date and link hint", () => {
  render(<ModelIntelligenceBadge metric={{ score: 37, version: "v5.0.2", description: "强生产级 · AA v5.0.2 Max配置", indexId: "model", updatedAt: 1796124324 }} status="ready" />);
  expect(screen.getByRole("link").title).toBe("强生产级 · AA v5.0.2 Max配置 · AA Intelligence Index v5.0.2 · 更新于 2026-12-01 · 分数以官网为准，点击查看模型页");
});
it.each([
  ["Frontier\u00e7\u00ba\u00a7\u00e6\u0097\u0097\u00e8\u0088\u00b0 · AA v5.0.2 Max\u00e9\u0085\u008d\u00e7\u00bd\u00ae", "Frontier级旗舰 · AA v5.0.2 Max配置"],
  ["强生产级 · AA v5.0.2 Max\u00e9\u0085\u008d\u00e7\u00bd\u00ae", "强生产级 · AA v5.0.2 Max配置"],
  ["强生产级 · AA v5.0.2 Max配置", "强生产级 · AA v5.0.2 Max配置"],
  ["Français · © 2026 · ß", "Français · © 2026 · ß"],
  ["invalid \u00e0\u0080\u0080", "invalid \u00e0\u0080\u0080"],
])("repairs only reversible API encoding corruption in %s", (description, expected) => {
  render(<ModelIntelligenceBadge metric={{ score: 62, version: "v5.0.2", description, indexId: "gpt-6-2-astra" }} status="ready" />);
  expect(screen.getByRole("link").title).toBe(`${expected} · AA Intelligence Index v5.0.2 · 分数以官网为准，点击查看模型页`);
});
it.each([null, -1, NaN, Infinity, 1e20])("does not invent an update date for invalid timestamp %s", (updatedAt) => {
  render(<ModelIntelligenceBadge metric={{ score: 37, version: null, description: null, updatedAt }} status="ready" />);
  expect(screen.getByText("智能分 37").title).not.toContain("更新于");
});
it("shows zero scores without inventing a version", () => {
  render(<ModelIntelligenceBadge metric={{ score: 0, version: null, description: null }} status="ready" />);
  expect(screen.getByText("智能分 0")).toBeTruthy();
});
it.each([["ready", "暂无"], ["loading", "加载中"], ["error", "暂不可用"]] as const)("shows an honest %s state", (status, text) => {
  render(<ModelIntelligenceBadge status={status} />);
  expect(screen.getByText(`智能分 ${text}`)).toBeTruthy();
});