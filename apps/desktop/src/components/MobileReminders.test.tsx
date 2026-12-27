// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

const native = vi.hoisted(() => ({
  checkPermissions: vi.fn(async () => ({ display: "granted" })),
  requestPermissions: vi.fn(async () => ({ display: "granted" })),
  getPending: vi.fn<() => Promise<{ notifications: Array<Record<string, any>> }>>(async () => ({ notifications: [] })),
  schedule: vi.fn<(options: { notifications: Array<Record<string, any>> }) => Promise<{ notifications: Array<Record<string, any>> }>>(async () => ({ notifications: [] })),
  cancel: vi.fn(async () => undefined),
}));

vi.mock("@capacitor/local-notifications", () => ({ LocalNotifications: native }));

import { MobileReminders } from "./MobileReminders";

beforeEach(() => {
  native.checkPermissions.mockResolvedValue({ display: "granted" });
  native.requestPermissions.mockResolvedValue({ display: "granted" });
  native.getPending.mockResolvedValue({ notifications: [] });
  localStorage.clear();
});
afterEach(() => { cleanup(); vi.clearAllMocks(); });

it("creates a future local question reminder with its own marker", async () => {
  render(<MobileReminders />);
  await waitFor(() => expect(native.getPending).toHaveBeenCalled());
  fireEvent.change(screen.getByLabelText("问题"), { target: { value: "回来继续整理答案" } });
  fireEvent.change(screen.getByLabelText("提醒时间"), { target: { value: "2099-01-02T09:30" } });
  fireEvent.click(screen.getByRole("button", { name: "创建提醒" }));
  await waitFor(() => expect(native.schedule).toHaveBeenCalledTimes(1));
  expect(native.schedule.mock.calls[0]?.[0]?.notifications[0]).toMatchObject({
    title: "问答提醒",
    body: "回来继续整理答案",
    extra: { miniqReminder: "miniq-mobile-question-reminder", at: "2099-01-02T01:30:00.000Z" },
  });
});

it("requests permission only when creating or explicitly allowing", async () => {
  native.checkPermissions.mockResolvedValue({ display: "prompt" });
  render(<MobileReminders />);
  await waitFor(() => expect(native.getPending).toHaveBeenCalled());
  expect(native.requestPermissions).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "允许本机提醒" }));
  await waitFor(() => expect(native.requestPermissions).toHaveBeenCalledTimes(1));
});

it("lists and cancels only marked reminders", async () => {
  native.getPending.mockResolvedValue({ notifications: [
    { id: 1, title: "其他通知", body: "保留" },
    { id: 820000000, title: "问答提醒", body: "要取消我", extra: { miniqReminder: "miniq-mobile-question-reminder" }, schedule: { at: new Date("2099-01-02T09:30:00") } },
  ] });
  render(<MobileReminders />);
  expect(await screen.findByText("要取消我")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "取消" }));
  await waitFor(() => expect(native.cancel).toHaveBeenCalledWith({ notifications: [{ id: 820000000 }] }));
  expect(native.cancel).not.toHaveBeenCalledWith({ notifications: [{ id: 1 }] });
});

it("checks every pending notification id before creating a reminder", async () => {
  native.getPending.mockResolvedValue({ notifications: [
    { id: 820000000, title: "其他通知", body: "占用提醒起始 ID" },
  ] });
  render(<MobileReminders />);
  await waitFor(() => expect(native.getPending).toHaveBeenCalled());
  fireEvent.change(screen.getByLabelText("问题"), { target: { value: "避免覆盖已有通知" } });
  fireEvent.change(screen.getByLabelText("提醒时间"), { target: { value: "2099-01-02T09:30" } });
  fireEvent.click(screen.getByRole("button", { name: "创建提醒" }));
  await waitFor(() => expect(native.schedule).toHaveBeenCalledTimes(1));
  expect(native.schedule.mock.calls[0]?.[0]?.notifications[0]?.id).toBe(820000001);
});

it("shows native errors without hiding the reminder section", async () => {
  native.getPending.mockRejectedValue(new Error("本机通知不可用"));
  render(<MobileReminders />);
  expect((await screen.findByRole("alert")).textContent).toContain("本机通知不可用");
  expect(screen.getByRole("heading", { name: "本机问答提醒" })).toBeTruthy();
});
