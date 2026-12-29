import { useCallback, useEffect, useRef, useState } from "react";
import type { RpcClient } from "../rpc";
import { importZaiwenKey, zaiwenSessionStatus, type ImportProvider } from "../zaiwenKeyImport";

interface ImportPrompt {
  sessionId: string;
}

/** Key creation shares a single cancellation and error lifecycle. */
function useImportOperation() {
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");
  const operation = useRef<AbortController | null>(null);
  const cancel = useCallback(() => {
    operation.current?.abort(); operation.current = null; setBusy(false);
  }, []);
  const run = useCallback(async (action: (signal: AbortSignal) => Promise<void>) => {
    if (operation.current) return;
    const cancellation = new AbortController();
    operation.current = cancellation; setBusy(true); setMessage("");
    try { await action(cancellation.signal); }
    catch (cause) {
      if (!cancellation.signal.aborted) setMessage(cause instanceof Error ? cause.message : "操作失败，请重试。");
    } finally {
      if (operation.current === cancellation) { operation.current = null; setBusy(false); }
    }
  }, []);
  useEffect(() => () => { operation.current?.abort(); operation.current = null; }, []);
  return { busy, message, setMessage, operation, cancel, run };
}

/** Observe login on the site; defer SSO and key creation until miniQ is active and confirmed. */
export function useZaiwenKeyImport(active: boolean, showPrompt: boolean, client?: RpcClient) {
  const [prompt, setPrompt] = useState<ImportPrompt | null>(null);
  const [configured, setConfigured] = useState(false);
  const { busy, message, setMessage, operation, cancel, run } = useImportOperation();
  const seen = useRef(new Set<string>());
  const session = useRef<string | null>(null);
  const current = useRef({ active: active && showPrompt, client });
  current.current = { active: active && showPrompt, client };

  const inspect = useCallback(async (valid: () => boolean) => {
    if (!client || client.mode !== "local" || client.sshHost) {
      if (valid()) setMessage("使用在问账号创建 API Key 仅支持桌面本机。");
      return false;
    }
    const status = await zaiwenSessionStatus();
    if (!valid()) return false;
    if (session.current !== status.sessionId) {
      cancel(); setPrompt(null); setMessage("");
      session.current = status.sessionId;
      seen.current.clear();
    }
    if (!status.supported) {
      setMessage("此平台尚不支持读取主站登录态，可在模型设置中登录账户或手动填写 API Key。");
      return false;
    }
    const { provider } = await client.call<{ provider: ImportProvider | null }>("settings.get");
    if (!valid() || session.current !== status.sessionId) return false;
    const hasSavedKey = !!provider?.hasApiKey;
    setConfigured(hasSavedKey);
    if (!status.sessionId || hasSavedKey) {
      cancel();
      setPrompt(null);
      return true;
    }
    const sessionId = status.sessionId;
    if (!showPrompt) {
      setPrompt({ sessionId });
      return true;
    }
    if (seen.current.has(sessionId)) return true;
    seen.current.add(sessionId);
    setPrompt({ sessionId });
    return true;
  }, [client, showPrompt, cancel, setMessage]);

  useEffect(() => {
    seen.current.clear();
    setMessage("");
    if (!active) { setPrompt(null); setConfigured(false); return; }
    let disposed = false;
    let timer: ReturnType<typeof setTimeout>;
    const poll = async () => {
      let again = true;
      try { again = await inspect(() => !disposed); }
      catch { if (!disposed) setMessage("暂时无法读取在问登录状态，请重新进入在问后切回 miniQ 重试。"); }
      if (!disposed && again) timer = setTimeout(() => void poll(), 3000);
    };
    void poll();
    return () => { disposed = true; clearTimeout(timer); cancel(); };
  }, [active, inspect, setMessage, cancel]);

  const dismiss = useCallback(() => {
    if (session.current) seen.current.add(session.current);
    cancel(); setPrompt(null);
  }, [cancel]);
  const confirm = async () => {
    if (!prompt || !client || operation.current || busy || !current.current.active) return;
    await run(async (signal) => {
      await importZaiwenKey(client, prompt.sessionId, signal);
      if (signal.aborted) return;
      setConfigured(true);
      setPrompt(null); setMessage("");
    });
  };
  return { prompt, configured, busy, message, confirm, dismiss };
}
