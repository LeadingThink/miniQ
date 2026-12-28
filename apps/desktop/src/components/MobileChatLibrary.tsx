import { History, Pencil, Plus, Trash2, X } from "lucide-react";
import { useMemo, useRef, useState } from "react";
import { threadLabel, type useMobileThreads } from "../mobileThreads";
import { MobileReminders } from "./MobileReminders";
import { MobileCloudTasks, mobileCloudTasksEnabled } from "./MobileCloudTasks";
import "./MobileChatLibrary.css";

type Library = ReturnType<typeof useMobileThreads>;

export function MobileChatLibrary({ library, blocked, disabled, apiKey, model, draft }: { library: Library; blocked: string; disabled: boolean; apiKey: string; model: string; draft: string }) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [page, setPage] = useState("");
  return <>
    <button className="icon-button" type="button" disabled={disabled} aria-label="对话与助手" aria-haspopup="dialog"
      onClick={() => { setPage("对话"); dialog.current?.showModal(); }}><History size={19} /></button>
    <dialog ref={dialog} className="chat-library" aria-label="对话与助手" onClose={() => setPage("")}>
      <header>
        {["对话", "记忆", "提醒", ...(mobileCloudTasksEnabled ? ["任务"] : [])].map(label => <button type="button" key={label} aria-pressed={page === label}
          onClick={() => setPage(label)}>{label}</button>)}
        <button type="button" aria-label="关闭助手" onClick={() => dialog.current?.close()}><X size={18} /></button>
      </header>
      {library.error && <p role="alert">{library.error}</p>}
      {page === "对话" && <ThreadList library={library} blocked={blocked} close={() => dialog.current?.close()} />}
      {page === "记忆" && <MemoryEditor library={library} />}
      {page === "提醒" && <MobileReminders />}
      {page === "任务" && <MobileCloudTasks key={apiKey || "no-api-key"} apiKey={apiKey} model={model} draft={draft} />}
    </dialog>
  </>;
}

function MemoryEditor({ library }: { library: Library }) {
  const [value, setValue] = useState(library.memory);
  const [status, setStatus] = useState("");
  function save(text: string) {
    if (!library.saveMemory(text)) return;
    setValue(text);
    setStatus(text ? "已保存，从下一次提问开始生效。" : "记忆已清除。");
  }
  return <section>
    <h3>希望 miniQ 记住什么？</h3>
    <p>保存在本机。保存后，本机所有移动问答都会把这段话随问题发给所选模型，切换账号后也会使用。清除后不再附带，已发送的内容不会撤回。</p>
    <textarea aria-label="个人记忆" rows={5} value={value} placeholder="例如：请用中文回答，先说结论，再给例子。"
      onChange={event => { setValue(event.target.value); setStatus(""); }} />
    <button type="button" className="library-primary" disabled={!value.trim() || value.trim() === library.memory} onClick={() => save(value.trim())}>保存记忆</button>
    <button type="button" disabled={!library.memory} onClick={() => save("")}>清除记忆</button>
    {status && <p role="status">{status}</p>}
  </section>;
}

function ThreadList({ library, blocked, close }: { library: Library; blocked: string; close: () => void }) {
  const [edit, setEdit] = useState<{ id: string; name: string; deleting: boolean }>();
  const rows = useMemo(() => library.threads.map(t => ({ thread: t, label: threadLabel(t) })), [library.threads]);
  return <section>
    <button type="button" className="library-primary" disabled={!!blocked} onClick={() => library.select() && close()}><Plus size={16} />新建对话</button>
    {blocked && <p role="status">{blocked}</p>}
    {rows.map(({ thread, label }) => {
      const current = library.current.id === thread.id;
      if (edit?.id === thread.id) return <div key={thread.id} className="library-row">
        {edit.deleting ? <span>删除此对话及草稿？</span> : <input aria-label="对话名称" value={edit.name} onChange={e => setEdit({ ...edit, name: e.target.value })} />}
        <button type="button" disabled={edit.deleting ? !!blocked && current : !edit.name.trim()} onClick={() => {
          if (edit.deleting ? library.remove(thread.id) : library.rename(thread.id, edit.name.trim())) setEdit(undefined);
        }}>{edit.deleting ? "确认删除" : "保存"}</button>
        <button type="button" onClick={() => setEdit(undefined)}>取消</button>
      </div>;
      return <div key={thread.id} className="library-row">
        <button type="button" aria-current={current} disabled={!!blocked && !current} onClick={() => {
          if (current || library.select(thread)) close();
        }}><span>{label}</span></button>
        <button type="button" aria-label={`重命名：${label}`} onClick={() => setEdit({ id: thread.id, name: label, deleting: false })}><Pencil size={16} /></button>
        <button type="button" aria-label={`删除对话：${label}`} disabled={current && !!blocked} onClick={() => setEdit({ id: thread.id, name: label, deleting: true })}><Trash2 size={16} /></button>
      </div>;
    })}
  </section>;
}
