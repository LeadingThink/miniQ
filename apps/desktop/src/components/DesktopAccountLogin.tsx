import { useEffect, useRef, useState } from "react";
import { IapApiError, loadOneApiAccount, logoutIapAccount, type OneApiAccount } from "../mobileIapAccount";
import { acquireDesktopAccountKey } from "../desktopAccountKey";
import { MobileAccountLogin } from "./MobileAccountLogin";
import "./DesktopAccountLogin.css";

export function DesktopAccountLogin(props: { disabled: boolean; onKey: (key: string) => void; onBusyChange: (busy: boolean) => void }) {
  const [account, setAccount] = useState<OneApiAccount | null>(null);
  const [pending, setPending] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [message, setMessage] = useState<string | null>(null);
  const working = useRef(false);
  const mounted = useRef(true);
  const busy = pending || props.disabled;
  useEffect(() => {
    mounted.current = true;
    let cancelled = false;
    void loadOneApiAccount().then((value) => { if (!cancelled) setAccount(value); })
      .catch((cause) => { if (!cancelled) setError(cause instanceof Error ? cause.message : "账户读取失败，请重试。"); })
      .finally(() => { if (!cancelled) setPending(false); });
    return () => { cancelled = true; mounted.current = false; };
  }, []);
  useEffect(() => { props.onBusyChange(pending); }, [pending, props.onBusyChange]);
  useEffect(() => () => props.onBusyChange(false), [props.onBusyChange]);
  const run = (action: () => Promise<void>) => {
    if (working.current || busy) return;
    working.current = true;
    setPending(true); setError(null); setMessage(null);
    void action().catch((cause) => {
      if (!mounted.current) return;
      if (cause instanceof IapApiError && cause.code === "-2") setAccount(null);
      setError(cause instanceof Error ? cause.message : "账户操作失败，请重试。");
    }).finally(() => { working.current = false; if (mounted.current) setPending(false); });
  };
  const fillKey = async () => {
    const key = await acquireDesktopAccountKey();
    if (!mounted.current) return;
    props.onKey(key);
    setMessage("已创建并填入新的 API Key，点击保存即可保留在 miniQ 本地使用。");
  };
  return <section className="desktop-account-login" aria-label="在问账户登录" aria-busy={pending}>
    <p>登录后会使用当前账户创建一个新的 API Key 并填入下方；平台仅在创建时展示一次，保存后保留在 miniQ 本地，可随时在此查看。也可以直接填写已有 API Key。</p>
    {pending && <p role="status">正在处理账户请求…</p>}
    {error && <p role="alert">{error}</p>}
    {message && <p role="status">{message}</p>}
    {!account ? <MobileAccountLogin embedded busy={busy} run={run} submitLabel="登录并创建 API Key"
      onLogin={async (value) => { if (mounted.current) setAccount(value); await fillKey(); }} /> : <>
      <p>当前账户：{account.phone} · 余额 ¥{account.balance.toFixed(4)}</p>
      <div className="desktop-account-actions">
        <button type="button" disabled={busy} onClick={() => run(fillKey)}>创建新 API Key</button>
        <button type="button" className="secondary" disabled={busy} onClick={() => run(async () => {
          await logoutIapAccount();
          if (mounted.current) { setAccount(null); setMessage("已退出账户登录。已保存的 API Key 仍可使用。"); }
        })}>退出账户登录</button>
      </div>
    </>}
  </section>;
}
