import type { useZaiwenKeyImport } from "../hooks/useZaiwenKeyImport";
import { Dialog } from "./ui/Dialog";
import { Button } from "./ui/Button";

export function ZaiwenKeyDialog({ open, keyImport }: {
  open: boolean;
  keyImport: ReturnType<typeof useZaiwenKeyImport>;
}) {
  return <Dialog open={open && !!keyImport.prompt} title="创建 API Key"
    description="检测到你已登录在问，可为 miniQ 创建一个新的专用 API Key 并保存到本地。"
    onClose={keyImport.dismiss} footer={<>
      <Button variant="secondary" data-autofocus onClick={keyImport.dismiss}>取消</Button>
      <Button disabled={keyImport.busy} onClick={() => void keyImport.confirm()}>
        {keyImport.busy ? "创建中…" : keyImport.message ? "重试" : "创建并使用"}
      </Button>
    </>}>
    <p>为保障账户安全，miniQ 不会读取已有 API Key，而是使用当前登录凭据创建一个新 Key。</p>
    <p>该 Key 在平台仅创建时展示一次；创建后将保留在 miniQ 本地，可随时在「设置 → 服务与远程」中查看和复制。</p>
    {keyImport.message && <p role="status">{keyImport.message}</p>}
  </Dialog>;
}
