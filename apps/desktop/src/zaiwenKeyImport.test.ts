import { beforeEach, expect, it, vi } from "vitest";
import { DEFAULT_PROVIDER_MODEL } from "./providerDefaults";
import type { RpcClient } from "./rpc";

const mocks = vi.hoisted(() => ({ invoke: vi.fn(), create: vi.fn(), native: true }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("./runtime", () => ({ isTauriRuntime: () => mocks.native }));
vi.mock("./desktopAccountKey", () => ({ acquireDesktopAccountKey: mocks.create }));
import { importZaiwenKey, zaiwenSessionStatus, type ImportProvider } from "./zaiwenKeyImport";

const provider: ImportProvider = { baseUrl: "https://other.test/v1", model: "custom", apiProtocol: "responses", hasApiKey: false };
const call = vi.fn();
const client = { mode: "local", call } as unknown as RpcClient;
const signal = () => new AbortController().signal;
beforeEach(() => {
  vi.resetAllMocks(); mocks.native = true;
  mocks.invoke.mockImplementation(async (name) => name === "zaiwen_session_status"
    ? { supported: true, sessionId: "session-a" } : undefined);
  mocks.create.mockResolvedValue("sk-created-fixture");
  call.mockResolvedValue({ provider });
});

it("authenticates with SSO cookie, creates a new key, and saves it locally in miniQ", async () => {
  await expect(importZaiwenKey(client, "session-a", signal())).resolves.toBeUndefined();
  expect(mocks.invoke).toHaveBeenCalledWith("zaiwen_account_login", { sessionId: "session-a" });
  expect(mocks.create).toHaveBeenCalledExactlyOnceWith("session-a", expect.any(AbortSignal));
  expect(call).toHaveBeenCalledWith("settings.update", { provider: {
    baseUrl: "https://oneapi.zaiwenai.com/v1", model: DEFAULT_PROVIDER_MODEL, apiProtocol: "auto", apiKey: "sk-created-fixture",
  } }, { signal: expect.any(AbortSignal) });
});

it("does not run SSO or create a key if miniQ already has a configured API key", async () => {
  call.mockResolvedValue({ provider: { ...provider, hasApiKey: true } });
  await expect(importZaiwenKey(client, "session-a", signal())).rejects.toThrow("已配置 API Key");
  expect(mocks.invoke).not.toHaveBeenCalledWith("zaiwen_account_login", expect.anything());
  expect(mocks.create).not.toHaveBeenCalled();
  expect(call).not.toHaveBeenCalledWith("settings.update", expect.anything(), expect.anything());
});

it("does not create a key if the main-site account changes before SSO or creation", async () => {
  mocks.invoke.mockResolvedValue({ supported: true, sessionId: "session-b" });
  await expect(importZaiwenKey(client, "session-a", signal())).rejects.toThrow("账号已变化");
  expect(mocks.create).not.toHaveBeenCalled(); expect(call).not.toHaveBeenCalled();
});

it("rejects the result if the account changes during creation", async () => {
  mocks.create.mockImplementation(async () => {
    mocks.invoke.mockResolvedValue({ supported: true, sessionId: "session-b" });
    return "sk-created-fixture";
  });
  await expect(importZaiwenKey(client, "session-a", signal())).rejects.toThrow("账号已变化");
  expect(mocks.create).toHaveBeenCalledOnce();
  expect(call).not.toHaveBeenCalledWith("settings.update", expect.anything(), expect.anything());
});

it("honors cancellation while checking the account before creation", async () => {
  const cancellation = new AbortController();
  mocks.invoke.mockImplementation(async (name) => {
    if (name === "zaiwen_account_login") { cancellation.abort(); return undefined; }
    return { supported: true, sessionId: "session-a" };
  });
  await expect(importZaiwenKey(client, "session-a", cancellation.signal)).rejects.toThrow();
  expect(mocks.create).not.toHaveBeenCalled();
  expect(call).not.toHaveBeenCalledWith("settings.update", expect.anything(), expect.anything());
});

it("does not save after cancellation during creation", async () => {
  const cancellation = new AbortController();
  mocks.create.mockImplementation(async () => { cancellation.abort(); return "sk-created-fixture"; });
  await expect(importZaiwenKey(client, "session-a", cancellation.signal)).rejects.toThrow();
  expect(call).not.toHaveBeenCalledWith("settings.update", expect.anything(), expect.anything());
});

it("never starts SSO or saves for browser preview, relay clients, or SSH targets", async () => {
  for (const target of [{ mode: "remote" }, { mode: "local", sshHost: "server" }]) {
    const remote = { ...target, call } as unknown as RpcClient;
    await expect(importZaiwenKey(remote, "session-a", signal())).rejects.toThrow("本机");
  }
  mocks.native = false;
  expect(await zaiwenSessionStatus()).toEqual({ supported: false, sessionId: null });
  await expect(importZaiwenKey(client, "session-a", signal())).rejects.toThrow("本机");
  expect(mocks.invoke).not.toHaveBeenCalled(); expect(mocks.create).not.toHaveBeenCalled();
});

it("propagates an SSO failure without creating a key or writing settings", async () => {
  mocks.invoke.mockImplementation(async (name) => {
    if (name === "zaiwen_account_login") throw "主站登录已过期，请重新登录在问。";
    return { supported: true, sessionId: "session-a" };
  });
  await expect(importZaiwenKey(client, "session-a", signal())).rejects.toThrow("主站登录已过期");
  expect(mocks.create).not.toHaveBeenCalled();
  expect(call).not.toHaveBeenCalledWith("settings.update", expect.anything(), expect.anything());
});

it("does not overwrite a provider configured while key creation was in flight", async () => {
  call.mockResolvedValueOnce({ provider }).mockResolvedValueOnce({ provider: { ...provider, hasApiKey: true } });
  await expect(importZaiwenKey(client, "session-a", signal())).rejects.toThrow("已配置 API Key");
  expect(call).not.toHaveBeenCalledWith("settings.update", expect.anything(), expect.anything());
});

it("does not save if the account changes during the final settings check", async () => {
  call.mockResolvedValueOnce({ provider }).mockImplementationOnce(async () => {
    mocks.invoke.mockResolvedValue({ supported: true, sessionId: "session-b" });
    return { provider };
  });
  await expect(importZaiwenKey(client, "session-a", signal())).rejects.toThrow("账号已变化");
  expect(call).not.toHaveBeenCalledWith("settings.update", expect.anything(), expect.anything());
});

it("propagates settings failures without reporting success", async () => {
  call.mockImplementation(async (method) => {
    if (method === "settings.update") throw new Error("写入失败");
    return { provider };
  });
  await expect(importZaiwenKey(client, "session-a", signal())).rejects.toThrow("写入失败");
});

it("does not write a key after cancellation during the final settings check", async () => {
  const cancellation = new AbortController();
  call.mockResolvedValueOnce({ provider }).mockImplementationOnce(async () => {
    cancellation.abort(); return { provider };
  });
  await expect(importZaiwenKey(client, "session-a", cancellation.signal)).rejects.toThrow();
  expect(call).not.toHaveBeenCalledWith("settings.update", expect.anything(), expect.anything());
});
