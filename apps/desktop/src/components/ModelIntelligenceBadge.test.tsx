// @vitest-environment jsdom
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { ModelIntelligenceBadge } from "./ModelIntelligenceBadge";

afterEach(cleanup);
it("matches the compact AA badge and preserves the full version in its tooltip", () => {
  render(<ModelIntelligenceBadge metric={{ score: 49, version: "v5.0.2", description: "强生产级" }} status="ready" />);
  expect(screen.getByText("智能分 49 · AA v5").title).toBe("强生产级 · AA v5.0.2");
});
it("shows zero scores without inventing a version", () => {
  render(<ModelIntelligenceBadge metric={{ score: 0, version: null, description: null }} status="ready" />);
  expect(screen.getByText("智能分 0")).toBeTruthy();
});
it.each([["ready", "暂无"], ["loading", "加载中"], ["error", "暂不可用"]] as const)("shows an honest %s state", (status, text) => {
  render(<ModelIntelligenceBadge status={status} />);
  expect(screen.getByText(`智能分 ${text}`)).toBeTruthy();
});