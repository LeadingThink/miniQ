import { invoke } from "@tauri-apps/api/core";
import { acquireDesktopAccountKey } from "./desktopAccountKey";
import { throwIfAborted } from "./abortSignal";
import { isTauriRuntime } from "./runtime";
import { DEFAULT_PROVIDER_MODEL, ZAIWEN_API_BASE_URL } from "./providerDefaults";
import type { RpcClient } from "./rpc";

export interface ZaiwenSessionStatus { supported: boolean; sessionId: string | null }
export interface ImportProvider {
  baseUrl: string;
  model: string;
  apiProtocol?: string;
  hasApiKey: boolean;
}

/** Returns an opaque session marker, never the main-site login token. */
export async function zaiwenSessionStatus(): Promise<ZaiwenSessionStatus> {
  if (!isTauriRuntime()) return { supported: false, sessionId: null };
  return invoke<ZaiwenSessionStatus>("zaiwen_session_status");
}

function assertLocalImport(client: RpcClient, signal: AbortSignal): void {
  if (!isTauriRuntime() || client.mode !== "local" || client.sshHost) {
    throw new Error("使用在问账号创建 API Key 仅支持桌面本机。");
  }
  throwIfAborted(signal);
}

/** Exchanges the main-site login for an isolated OneAPI cookie, creates a new key, and saves it locally. */
export async function importZaiwenKey(
  client: RpcClient, sessionId: string, signal: AbortSignal,
): Promise<void> {
  assertLocalImport(client, signal);
  await validateSession(sessionId, signal);
  const existing = await client.call<{ provider: ImportProvider | null }>("settings.get", undefined, { signal });
  if (existing.provider?.hasApiKey) throw new Error("miniQ 已配置 API Key，请在模型设置中更换。");
  await validateSession(sessionId, signal);
  await invoke("zaiwen_account_login", { sessionId }).catch((cause: unknown) => {
    // The native SSO command emits fixed messages, without response bodies or credential URLs.
    throw new Error(typeof cause === "string" ? cause : "在问账户连接失败，请重试。");
  });
  await validateSession(sessionId, signal);
  const apiKey = await acquireDesktopAccountKey(sessionId, signal);
  await validateSession(sessionId, signal);
  const { provider } = await client.call<{ provider: ImportProvider | null }>("settings.get", undefined, { signal });
  if (provider?.hasApiKey) throw new Error("miniQ 已配置 API Key，请在模型设置中更换。");
  await validateSession(sessionId, signal);
  await client.call("settings.update", { provider: {
    baseUrl: ZAIWEN_API_BASE_URL,
    model: DEFAULT_PROVIDER_MODEL,
    apiProtocol: "auto",
    apiKey,
  } }, { signal });
}

async function validateSession(sessionId: string, signal: AbortSignal): Promise<void> {
  throwIfAborted(signal);
  const status = await zaiwenSessionStatus();
  throwIfAborted(signal);
  if (!status.supported || status.sessionId !== sessionId) throw new Error("在问账号已变化，请重新确认创建。");
}
