import { ModelRankingLink } from "./ModelRankingLink";
import { Check, ChevronDown, X } from "lucide-react";
import { useEffect, useId, useMemo, useRef, useState, type RefObject } from "react";
import { createPortal } from "react-dom";
import type { useMobileChatModels } from "../hooks/useMobileChatModels";
import { useModelIntelligence } from "../hooks/useModelIntelligence";
import { ModelIntelligenceBadge } from "./ModelIntelligenceBadge";
import { sortModelsByIntelligence } from "../modelIntelligence";

type Catalog = Omit<ReturnType<typeof useMobileChatModels>, "transcribeModel">;

export function MobileModelPicker({ catalog, disabled }: { catalog: Catalog; disabled: boolean }) {
  const [open, setOpen] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const dialogId = useId();
  const available = !disabled && !catalog.loading && catalog.models.length > 0;
  const close = () => setOpen(false);

  useEffect(() => { if (!available) setOpen(false); }, [available]);

  return <div className="mobile-chat-model-picker">
    <button ref={trigger} type="button" className="mobile-chat-model-trigger" aria-label="问答模型"
      aria-expanded={open && available} aria-haspopup="dialog" aria-controls={dialogId}
      disabled={!available} title={catalog.model} onClick={() => setOpen(true)}>
      <span>{catalog.loading ? "加载模型…" : catalog.model || "选择模型"}</span><ChevronDown size={14} />
    </button>
    {open && available && <ModelDialog catalog={catalog} id={dialogId} trigger={trigger} onClose={close} />}
  </div>;
}

function ModelDialog({ catalog, id, trigger, onClose }: { catalog: Catalog; id: string; trigger: RefObject<HTMLButtonElement | null>; onClose: () => void }) {
  const [search, setSearch] = useState("");
  const intelligence = useModelIntelligence(true);
  const dialog = useRef<HTMLDialogElement>(null);
  const input = useRef<HTMLInputElement>(null);
  const results = useRef<HTMLDivElement>(null);
  const options = useMemo(() => sortModelsByIntelligence(catalog.models.filter((model) => model.toLowerCase().includes(search.trim().toLowerCase())), intelligence.models), [catalog.models, search, intelligence.models]);

  useEffect(() => {
    const element = dialog.current!;
    // The native top layer keeps this sheet above WKWebView's composited
    // scrolling content and makes the conversation behind it inert.
    element.showModal();
    input.current?.focus({ preventScroll: true });
    return () => { element.close(); trigger.current?.focus({ preventScroll: true }); };
  }, [trigger]);

  return createPortal(<dialog ref={dialog} id={id} className="mobile-chat-model-dialog" aria-labelledby={`${id}-title`}
    onCancel={(event) => { event.preventDefault(); onClose(); }}
    onClick={(event) => {
      if (event.target !== event.currentTarget) return;
      const rect = event.currentTarget.getBoundingClientRect();
      if (event.clientX < rect.left || event.clientX > rect.right || event.clientY < rect.top || event.clientY > rect.bottom) onClose();
    }}>
    <header className="mobile-chat-model-heading">
      <h2 id={`${id}-title`}>选择问答模型</h2>
      <button type="button" className="icon-button" aria-label="关闭模型选择" onClick={onClose}><X size={18} /></button>
    </header>
    <ModelRankingLink />
    <input ref={input} className="mobile-chat-model-search" aria-label="搜索模型" placeholder="搜索文本模型" type="search"
      value={search} onChange={(event) => setSearch(event.target.value)} onKeyDown={(event) => {
        if (event.key === "ArrowDown") { event.preventDefault(); results.current?.querySelector<HTMLElement>("[role=option]")?.focus(); }
      }} />
    <div ref={results} className="mobile-chat-model-results" role="listbox" aria-label="可用文本模型" onKeyDown={(event) => {
      const items = [...event.currentTarget.querySelectorAll<HTMLElement>("[role=option]")];
      const current = items.indexOf(event.target as HTMLElement);
      const next = event.key === "ArrowDown" ? Math.min(current + 1, items.length - 1)
        : event.key === "ArrowUp" ? Math.max(current - 1, 0)
          : event.key === "Home" ? 0 : event.key === "End" ? items.length - 1 : null;
      if (next !== null) { event.preventDefault(); items[next]?.focus(); }
    }}>
      {options.map((model) => <div tabIndex={0} role="option" aria-label={model} aria-selected={model === catalog.model} key={model}
        onKeyDown={(event) => { if (event.target === event.currentTarget && (event.key === "Enter" || event.key === " ")) { event.preventDefault(); event.currentTarget.click(); } }}
        onClick={() => { catalog.selectModel(model); onClose(); }}>
        <span className="mobile-chat-model-option-name">{model}</span>
        <ModelIntelligenceBadge metric={intelligence.models?.[model]} status={intelligence.status} />
        {model === catalog.model && <Check size={16} aria-hidden="true" />}
      </div>)}
      {!options.length && <p role="status">没有匹配的文本模型</p>}
    </div>
  </dialog>, document.body);
}
