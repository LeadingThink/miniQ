import { useState } from "react";
import { createOneApiKey, type OneApiKey } from "../mobileIapAccount";
import type { AccountAction } from "./MobileAccountLogin";
import { copyText } from "../fileActions";

function KeyItem({ item, busy, run }: { item: OneApiKey; busy: boolean; run: AccountAction }) {
  const [visible, setVisible] = useState(false);
  const [copied, setCopied] = useState(false);
  return <li className="mobile-account-key">
    <strong>{item.remark || "未命名 Key"}</strong>
    <input aria-label={`${item.remark || "未命名 Key"} 的 API Key`} readOnly type={visible ? "text" : "password"} value={item.sk}
      autoComplete="off" spellCheck={false} onFocus={(event) => event.currentTarget.select()} />
    <div className="mobile-account-actions">
      <button type="button" className="secondary" onClick={() => setVisible(!visible)}>{visible ? "隐藏" : "显示"}</button>
      <button type="button" disabled={busy} onClick={() => run(async () => {
        try { await copyText(item.sk); setCopied(true); }
        catch { throw new Error("复制失败，请显示 Key 后长按复制。"); }
      })}>{copied ? "已复制" : "复制 Key"}</button>
    </div>
  </li>;
}

export function MobileAccountKeys(props: { busy: boolean; run: AccountAction }) {
  const [remark, setRemark] = useState("miniQ");
  const [createdKeys, setCreatedKeys] = useState<OneApiKey[]>([]);
  return <section aria-label="手动创建 API Key" className="mobile-account-keys">
    <h2>创建与复制 API Key</h2>
    <p>每次点击都会使用当前账户创建一个新的 API Key（共享所属账户余额）。平台仅在创建时展示一次，请复制后返回上一页粘贴并保存在 miniQ 本地。</p>
    <label className="mobile-entry-field">Key 名称<input value={remark} disabled={props.busy} onChange={(event) => setRemark(event.target.value)} /></label>
    <button type="button" disabled={props.busy} onClick={() => props.run(async () => {
      const created = await createOneApiKey(remark);
      setCreatedKeys((current) => [created, ...current.filter((item) => item.key_id !== created.key_id)]);
    })}>创建 API Key</button>
    {createdKeys.length > 0 && <div role="status">
      <p>Key 已创建，平台仅在本次创建时展示一次，请复制保存。</p>
      <ul className="mobile-account-key-list">
        {createdKeys.map((item) => <KeyItem key={item.key_id} item={item} busy={props.busy} run={props.run} />)}
      </ul>
    </div>}
  </section>;
}
