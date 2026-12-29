// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { RpcClient } from "../rpc";
import { useZaiwenKeyImport } from "../hooks/useZaiwenKeyImport";
import { ZaiwenKeyDialog } from "./ZaiwenKeyDialog";

const mocks = vi.hoisted(() => ({ status: vi.fn(), save: vi.fn() }));
vi.mock("../zaiwenKeyImport", async (original) => ({ ...(await original<typeof import("../zaiwenKeyImport")>()),
  zaiwenSessionStatus: mocks.status, importZaiwenKey: mocks.save,
}));
const provider = { baseUrl: "https://other.test/v1", model: "other", hasApiKey: false };
const client = { mode: "local", call: vi.fn() } as unknown as RpcClient;

function Chooser({ active }: { active: boolean }) {
  const keyImport = useZaiwenKeyImport(active, active, client);
  return <ZaiwenKeyDialog open={active} keyImport={keyImport} />;
}
beforeEach(() => {
  vi.resetAllMocks(); mocks.status.mockResolvedValue({ supported: true, sessionId: "opaque-session" });
  vi.mocked(client.call).mockResolvedValue({ provider });
  mocks.save.mockResolvedValue(undefined);
});
afterEach(cleanup);

it("prompts to create a new key without listing existing keys, and creates only after confirmation", async () => {
  render(<Chooser active />);
  const dialog = await screen.findByRole("dialog", { name: "创建 API Key" });
  expect(screen.queryByRole("radio")).toBeNull();
  expect(dialog.textContent).toContain("不会读取已有 API Key");
  expect(dialog.textContent).toContain("仅创建时展示一次");
  expect(dialog.textContent).toContain("设置 → 服务与远程");
  expect(mocks.save).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "创建并使用" }));
  await waitFor(() => expect(mocks.save).toHaveBeenCalledWith(client, "opaque-session", expect.any(AbortSignal)));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
});

it("reopens on re-entry when previously cancelled without configuring a key", async () => {
  vi.mocked(client.call).mockResolvedValue({ provider: null });
  const { rerender } = render(<Chooser active={false} />);
  expect(mocks.status).not.toHaveBeenCalled();
  rerender(<Chooser active />);
  await screen.findByRole("dialog", { name: "创建 API Key" });
  fireEvent.click(screen.getByRole("button", { name: "取消" }));
  expect(screen.queryByRole("dialog")).toBeNull();
  rerender(<Chooser active={false} />);
  rerender(<Chooser active />);
  await screen.findByRole("dialog", { name: "创建 API Key" });
  expect(mocks.save).not.toHaveBeenCalled();
});

it("leaves settings untouched when the user cancels", async () => {
  render(<Chooser active />);
  await screen.findByRole("dialog", { name: "创建 API Key" });
  fireEvent.click(screen.getByRole("button", { name: "取消" }));
  expect(mocks.save).not.toHaveBeenCalled();
});

it("shows progress during creation and allows retry on failure", async () => {
  let fail!: (reason: Error) => void;
  mocks.save.mockImplementationOnce(() => new Promise((_resolve, reject) => { fail = reject; }));
  render(<Chooser active />);
  fireEvent.click(await screen.findByRole("button", { name: "创建并使用" }));
  expect(screen.getByRole("button", { name: "创建中…" }).hasAttribute("disabled")).toBe(true);
  fail(new Error("主站 SSO 暂不可用"));
  const retry = await screen.findByRole("button", { name: "重试" });
  expect(screen.getByText("主站 SSO 暂不可用")).toBeTruthy();
  fireEvent.click(retry);
  await waitFor(() => expect(mocks.save).toHaveBeenCalledTimes(2));
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
});

it("does not offer automatic creation on an unsupported engine", async () => {
  mocks.status.mockResolvedValue({ supported: false, sessionId: null });
  render(<Chooser active />);
  await waitFor(() => expect(mocks.status).toHaveBeenCalled());
  expect(screen.queryByRole("dialog")).toBeNull(); expect(mocks.save).not.toHaveBeenCalled();
});
