// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { ProviderOnboardingPrompt } from "./ProviderOnboardingPrompt";
import { getSendBlockedReason } from "./AppShell";
import type { MiniqAppController } from "../hooks/useMiniqApp";

afterEach(cleanup);

it("keeps setup recoverable after deferring without persisting dismissal", () => {
  const open = vi.fn();
  const storage = vi.spyOn(Storage.prototype, "setItem");
  const view = render(<ProviderOnboardingPrompt onOpenSettings={open} />);
  fireEvent.click(screen.getByRole("button", { name: "稍后处理" }));
  fireEvent.click(screen.getByRole("button", { name: "配置模型服务" }));
  expect(open).toHaveBeenCalledOnce();
  expect(storage).not.toHaveBeenCalled();
  view.unmount();
  render(<ProviderOnboardingPrompt onOpenSettings={open} />);
  fireEvent.click(screen.getByRole("button", { name: "去设置" }));
  expect(open).toHaveBeenCalledTimes(2);
  storage.mockRestore();
});

it("identifies model initialization as local miniQ session data", () => {
  const app = {
    catalog: { currentSessionId: null, selectedWorkspace: null },
    connection: { providerConfigured: false },
    sessionModel: { ready: false, pending: false, error: null },
  } as unknown as MiniqAppController;
  expect(getSendBlockedReason(app)).toContain("配置模型服务");
  app.catalog.selectedWorkspace = { id: "workspace" } as MiniqAppController["catalog"]["selectedWorkspace"];
  expect(getSendBlockedReason(app)).toContain("配置模型服务");
  app.connection.providerConfigured = true;
  expect(getSendBlockedReason(app)).toBe("正在读取 miniQ 本地会话数据，请稍候");
  app.sessionModel.error = "failed";
  expect(getSendBlockedReason(app)).toBe("miniQ 本地会话数据读取失败，请重试");
  Object.assign(app.sessionModel, { error: null });
  app.sessionModel.pending = true;
  expect(getSendBlockedReason(app)).toBe("正在保存模型配置，请稍候");
  app.sessionModel.pending = false;
  app.catalog.currentSessionId = "existing";
  app.sessionModel.error = "failed";
  expect(getSendBlockedReason(app)).toBe("miniQ 本地会话数据读取失败，请重试");
  Object.assign(app.sessionModel, { error: null });
  expect(getSendBlockedReason(app)).toBe("正在读取 miniQ 本地会话数据，请稍候");
  app.sessionModel.ready = true;
  expect(getSendBlockedReason(app)).toBeUndefined();
});
