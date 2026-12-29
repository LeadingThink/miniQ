// @vitest-environment jsdom
import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { RpcClient } from "../rpc";

const mocks = vi.hoisted(() => ({ status: vi.fn(), save: vi.fn() }));
vi.mock("../zaiwenKeyImport", async (original) => ({ ...(await original<typeof import("../zaiwenKeyImport")>()),
  zaiwenSessionStatus: mocks.status, importZaiwenKey: mocks.save,
}));
import { useZaiwenKeyImport } from "./useZaiwenKeyImport";

const provider = { baseUrl: "https://other.test/v1", model: "custom", hasApiKey: false };
const client = { mode: "local", call: vi.fn() } as unknown as RpcClient;
beforeEach(() => {
  vi.resetAllMocks(); mocks.status.mockResolvedValue({ supported: true, sessionId: "session-a" });
  vi.mocked(client.call).mockResolvedValue({ provider });
  mocks.save.mockResolvedValue(undefined);
});
afterEach(() => { cleanup(); vi.useRealTimers(); });

it("opens the creation prompt after login and only creates a key after confirmation", async () => {
  const { result, rerender } = renderHook(({ active }) => useZaiwenKeyImport(active, active, client), { initialProps: { active: false } });
  expect(mocks.status).not.toHaveBeenCalled(); expect(mocks.save).not.toHaveBeenCalled();
  rerender({ active: true });
  await waitFor(() => expect(result.current.prompt).toEqual({ sessionId: "session-a" }));
  expect(mocks.save).not.toHaveBeenCalled();
  await act(async () => { await result.current.confirm(); });
  expect(mocks.save).toHaveBeenCalledExactlyOnceWith(client, "session-a", expect.any(AbortSignal));
  expect(result.current.prompt).toBeNull(); expect(result.current.configured).toBe(true);
});

it("detects login without a page reload and does not reopen a dismissed prompt automatically", async () => {
  vi.useFakeTimers(); mocks.status.mockResolvedValue({ supported: true, sessionId: null });
  const { result } = renderHook(() => useZaiwenKeyImport(true, true, client));
  await act(async () => {});
  expect(result.current.prompt).toBeNull(); expect(mocks.save).not.toHaveBeenCalled();
  mocks.status.mockResolvedValue({ supported: true, sessionId: "session-a" });
  await act(async () => { await vi.advanceTimersByTimeAsync(3000); });
  expect(result.current.prompt).toEqual({ sessionId: "session-a" });
  act(() => result.current.dismiss());
  await act(async () => { await vi.advanceTimersByTimeAsync(6000); });
  expect(result.current.prompt).toBeNull(); expect(mocks.save).not.toHaveBeenCalled();
});

it("reopens the prompt for a different account", async () => {
  vi.useFakeTimers();
  const { result } = renderHook(() => useZaiwenKeyImport(true, true, client));
  await act(async () => {});
  act(() => result.current.dismiss());
  mocks.status.mockResolvedValue({ supported: true, sessionId: "session-b" });
  await act(async () => { await vi.advanceTimersByTimeAsync(3000); });
  expect(result.current.prompt).toEqual({ sessionId: "session-b" });
  expect(mocks.save).not.toHaveBeenCalled();
});

it("aborts creation when deactivated and ignores a late result", async () => {
  let finish!: () => void;
  mocks.save.mockImplementation(() => new Promise<void>((resolve) => { finish = resolve; }));
  const { result, rerender } = renderHook(({ active }) => useZaiwenKeyImport(active, active, client), { initialProps: { active: true } });
  await waitFor(() => expect(result.current.prompt).toEqual({ sessionId: "session-a" }));
  let saving!: Promise<void>;
  act(() => { saving = result.current.confirm(); });
  const signal = mocks.save.mock.calls[0][2] as AbortSignal;
  rerender({ active: false });
  expect(signal.aborted).toBe(true);
  await act(async () => { finish(); await saving; });
  expect(result.current.configured).toBe(false);
});

it("does not create a key when a user cancels the prompt", async () => {
  const { result } = renderHook(() => useZaiwenKeyImport(true, true, client));
  await waitFor(() => expect(result.current.prompt).toEqual({ sessionId: "session-a" }));
  act(() => result.current.dismiss());
  expect(result.current.prompt).toBeNull(); expect(mocks.save).not.toHaveBeenCalled();
});

it("keeps configured credentials and leaves replacement to model settings", async () => {
  const configured = { ...provider, baseUrl: "https://oneapi.zaiwenai.com/v1/", hasApiKey: true };
  vi.mocked(client.call).mockResolvedValue({ provider: configured });
  const { result } = renderHook(() => useZaiwenKeyImport(true, true, client));
  await waitFor(() => expect(result.current.configured).toBe(true));
  expect(result.current.prompt).toBeNull(); expect(mocks.save).not.toHaveBeenCalled();
});

it("detects a configured key before the main-site account has logged in", async () => {
  mocks.status.mockResolvedValue({ supported: true, sessionId: null });
  vi.mocked(client.call).mockResolvedValue({ provider: { ...provider, baseUrl: "https://oneapi.zaiwenai.com/v1", hasApiKey: true } });
  const { result } = renderHook(() => useZaiwenKeyImport(true, true, client));
  await waitFor(() => expect(result.current.configured).toBe(true));
  expect(result.current.prompt).toBeNull(); expect(mocks.save).not.toHaveBeenCalled();
});

it("reopens the prompt on re-entry when previously cancelled without configuring a key", async () => {
  vi.mocked(client.call).mockResolvedValue({ provider: null });
  const { result, rerender } = renderHook(({ active }) => useZaiwenKeyImport(active, active, client), { initialProps: { active: true } });
  await waitFor(() => expect(result.current.prompt).toEqual({ sessionId: "session-a" }));
  act(() => result.current.dismiss());
  rerender({ active: false }); rerender({ active: true });
  await waitFor(() => expect(result.current.prompt).toEqual({ sessionId: "session-a" }));
  expect(result.current.configured).toBe(false);
  expect(mocks.save).not.toHaveBeenCalled();
});

it("rechecks settings on re-entry and prompts if a previously configured key was removed", async () => {
  const configured = { ...provider, baseUrl: "https://oneapi.zaiwenai.com/v1", hasApiKey: true };
  vi.mocked(client.call).mockResolvedValue({ provider: configured });
  const { result, rerender } = renderHook(({ active }) => useZaiwenKeyImport(active, active, client), { initialProps: { active: true } });
  await waitFor(() => expect(result.current.configured).toBe(true));
  rerender({ active: false });
  vi.mocked(client.call).mockResolvedValue({ provider: { ...configured, hasApiKey: false } });
  rerender({ active: true });
  await waitFor(() => expect(result.current.prompt).toEqual({ sessionId: "session-a" }));
  expect(result.current.configured).toBe(false); expect(mocks.save).not.toHaveBeenCalled();
});

it("stops prompting after the created key is saved to miniQ", async () => {
  const { result, rerender } = renderHook(({ active }) => useZaiwenKeyImport(active, active, client), { initialProps: { active: true } });
  await waitFor(() => expect(result.current.prompt).toEqual({ sessionId: "session-a" }));
  mocks.save.mockImplementation(async () => {
    vi.mocked(client.call).mockResolvedValue({ provider: { ...provider, hasApiKey: true } });
  });
  await act(async () => { await result.current.confirm(); });
  expect(result.current.configured).toBe(true);
  rerender({ active: false }); rerender({ active: true });
  await act(async () => {});
  expect(result.current.prompt).toBeNull();
});

it("prepares the prompt on the site without starting SSO until confirmed on miniQ", async () => {
  const { result, rerender } = renderHook(({ show }) => useZaiwenKeyImport(true, show, client), { initialProps: { show: false } });
  await waitFor(() => expect(result.current.prompt).toEqual({ sessionId: "session-a" }));
  expect(mocks.save).not.toHaveBeenCalled();
  rerender({ show: true });
  expect(result.current.prompt).toEqual({ sessionId: "session-a" });
  expect(mocks.save).not.toHaveBeenCalled();
});

it("clears a prepared prompt if the user logs out before switching", async () => {
  vi.useFakeTimers();
  const { result, rerender } = renderHook(({ show }) => useZaiwenKeyImport(true, show, client), { initialProps: { show: false } });
  await act(async () => {});
  expect(result.current.prompt).toEqual({ sessionId: "session-a" });
  mocks.status.mockResolvedValue({ supported: true, sessionId: null });
  await act(async () => { await vi.advanceTimersByTimeAsync(3000); });
  expect(result.current.prompt).toBeNull();
  rerender({ show: true });
  await act(async () => {});
  expect(mocks.save).not.toHaveBeenCalled();
});

it("opens the prompt for an official endpoint with no saved key", async () => {
  vi.mocked(client.call).mockResolvedValue({ provider: { ...provider, baseUrl: "https://oneapi.zaiwenai.com/v1", hasApiKey: false } });
  const { result } = renderHook(() => useZaiwenKeyImport(true, true, client));
  await waitFor(() => expect(result.current.prompt).toEqual({ sessionId: "session-a" }));
  expect(result.current.configured).toBe(false);
  expect(mocks.save).not.toHaveBeenCalled();
});

it("keeps polling during creation and aborts it when the account changes", async () => {
  vi.useFakeTimers();
  let finish!: () => void;
  mocks.save.mockImplementationOnce(() => new Promise<void>((resolve) => { finish = resolve; }));
  const { result } = renderHook(() => useZaiwenKeyImport(true, true, client));
  await act(async () => {});
  let saving!: Promise<void>;
  act(() => { saving = result.current.confirm(); });
  const signal = mocks.save.mock.calls[0][2] as AbortSignal;
  mocks.status.mockResolvedValue({ supported: true, sessionId: "session-b" });
  await act(async () => { await vi.advanceTimersByTimeAsync(3000); });
  expect(signal.aborted).toBe(true);
  await act(async () => { finish(); await saving; });
  expect(result.current.prompt).toEqual({ sessionId: "session-b" });
  expect(result.current.configured).toBe(false);
});

it("reports unsupported capabilities without creating a key", async () => {
  mocks.status.mockResolvedValue({ supported: false, sessionId: null });
  const { result } = renderHook(() => useZaiwenKeyImport(true, true, client));
  await waitFor(() => expect(result.current.message).toContain("尚不支持"));
  expect(result.current.prompt).toBeNull(); expect(mocks.save).not.toHaveBeenCalled();
});

it("reports creation failures and allows retrying", async () => {
  mocks.save.mockRejectedValueOnce(new Error("SSO 暂不可用"));
  const { result } = renderHook(() => useZaiwenKeyImport(true, true, client));
  await waitFor(() => expect(result.current.prompt).toEqual({ sessionId: "session-a" }));
  await act(async () => { await result.current.confirm(); });
  expect(result.current.message).toBe("SSO 暂不可用");
  expect(result.current.prompt).toEqual({ sessionId: "session-a" });
  await act(async () => { await result.current.confirm(); });
  expect(mocks.save).toHaveBeenCalledTimes(2);
  expect(result.current.configured).toBe(true);
});

it("honors cancellation while rechecking a prepared prompt on return to miniQ", async () => {
  const { result, rerender } = renderHook(({ show }) => useZaiwenKeyImport(true, show, client), { initialProps: { show: false } });
  await waitFor(() => expect(result.current.prompt).toEqual({ sessionId: "session-a" }));
  let finish!: (value: { supported: boolean; sessionId: string }) => void;
  mocks.status.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
  rerender({ show: true });
  act(() => result.current.dismiss());
  await act(async () => finish({ supported: true, sessionId: "session-a" }));
  expect(result.current.prompt).toBeNull();
  expect(mocks.save).not.toHaveBeenCalled();
});

it("aborts in-flight creation if miniQ is configured elsewhere", async () => {
  vi.useFakeTimers();
  let finish!: () => void;
  mocks.save.mockImplementationOnce(() => new Promise<void>((resolve) => { finish = resolve; }));
  const { result } = renderHook(() => useZaiwenKeyImport(true, true, client));
  await act(async () => {});
  let saving!: Promise<void>;
  act(() => { saving = result.current.confirm(); });
  const signal = mocks.save.mock.calls[0][2] as AbortSignal;
  vi.mocked(client.call).mockResolvedValue({ provider: { ...provider, hasApiKey: true } });
  await act(async () => { await vi.advanceTimersByTimeAsync(3000); });
  expect(signal.aborted).toBe(true);
  expect(result.current.configured).toBe(true);
  expect(result.current.prompt).toBeNull();
  await act(async () => { finish(); await saving; });
  expect(result.current.prompt).toBeNull();
});
