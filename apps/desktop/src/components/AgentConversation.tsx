import { ArrowLeft, ArrowUp, LoaderCircle, RefreshCw } from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import type { RpcClient } from "../rpc";
import type { AgentSummary } from "./AgentSummary";
import { AgentAvatar } from "./AgentSummary";
import "./AgentConversation.css";

type Cursor = { revision: number; before: number };
type Entry = {
  index: number;
  role: string;
  textCharacters: number;
  toolCount: number;
  imageCount: number;
};
type HistoryPage = { revision: number; entries: Entry[]; nextCursor: Cursor | null };
type AgentMessage = { role?: string; content?: unknown; createdAt?: string };

type Props = {
  client: RpcClient;
  sessionId: string;
  parentTitle?: string;
  agent: AgentSummary;
  onBack: () => void;
};

function contentText(content: unknown): string {
  if (typeof content === "string") return content;
  if (Array.isArray(content)) {
    return content
      .map((part) => typeof part === "string" ? part : (part as { text?: string }).text ?? "")
      .join("");
  }
  return content == null ? "" : JSON.stringify(content, null, 2);
}

export function AgentConversation({ client, sessionId, parentTitle, agent, onBack }: Props) {
  const [entries, setEntries] = useState<Entry[]>([]);
  const [messages, setMessages] = useState<Record<number, AgentMessage>>({});
  const [cursor, setCursor] = useState<Cursor | null>(null);
  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const draftKey = `miniq.agentDraft:${client.storageScope}:${sessionId}:${agent.agentId}`;
  const [draft, setDraft] = useState(() => localStorage.getItem(draftKey) ?? "");
  const [sending, setSending] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const load = useCallback(async (reset = true) => {
    setRefreshing(true);
    setError(null);
    try {
      const page = await client.call<HistoryPage>("agent.history", {
        sessionId,
        agentId: agent.agentId,
        cursor: reset ? null : cursor,
        limit: 50,
      });
      const loaded = await Promise.all(page.entries.map(async (entry) => {
        try {
          const result = await client.call<{ message: AgentMessage }>("agent.message", {
            sessionId,
            agentId: agent.agentId,
            revision: page.revision,
            index: entry.index,
          });
          return [entry.index, result.message] as const;
        } catch {
          return [entry.index, { role: entry.role, content: "无法读取此条消息" }] as const;
        }
      }));
      setMessages((current) => ({ ...current, ...Object.fromEntries(loaded) }));
      setEntries((current) => reset ? page.entries : [...page.entries, ...current]);
      setCursor(page.nextCursor);
    } catch (cause) {
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setLoading(false);
      setRefreshing(false);
    }
  }, [client, sessionId, agent.agentId, cursor]);

  useEffect(() => {
    setEntries([]);
    setMessages({});
    setCursor(null);
    setLoading(true);
    setDraft(localStorage.getItem(draftKey) ?? "");
    void load(true);
  }, [agent.agentId, sessionId]); // load is intentionally keyed by the active target.

  useEffect(() => {
    if (draft) localStorage.setItem(draftKey, draft);
    else localStorage.removeItem(draftKey);
  }, [draft, draftKey]);

  useEffect(() => {
    const timer = window.setInterval(() => void load(true), 2500);
    return () => window.clearInterval(timer);
  }, [load]);

  const ordered = useMemo(() => [...entries].sort((a, b) => a.index - b.index), [entries]);
  const send = async () => {
    const content = draft.trim();
    if (!content || sending) return;
    setSending(true);
    setError(null);
    setDraft("");
    try {
      await client.call("agent.sendMessage", { sessionId, agentId: agent.agentId, message: content });
      await load(true);
    } catch (cause) {
      setDraft(content);
      setError(cause instanceof Error ? cause.message : String(cause));
    } finally {
      setSending(false);
    }
  };

  return (
    <section className="agent-conversation" aria-label={`${agent.name} 子代理对话`}>
      <header className="agent-conversation-header">
        <button type="button" className="agent-conversation-back" onClick={onBack} aria-label="返回主对话">
          <ArrowLeft size={17} />
          <span>{parentTitle || "主对话"}</span>
        </button>
        <div className="agent-conversation-identity">
          <AgentAvatar seed={agent.agentId} name={agent.name} status={agent.status} />
          <div>
            <strong>{agent.name}</strong>
            <small>{agent.description || "子代理对话"}</small>
          </div>
        </div>
        <button type="button" className="icon-button" onClick={() => void load(true)} disabled={refreshing} aria-label="刷新子代理对话">
          <RefreshCw size={15} className={refreshing ? "agent-refresh-spin" : undefined} />
        </button>
      </header>
      <div className="agent-lineage" aria-label="对话层级">
        <span>{parentTitle || "主对话"}</span><span>/</span><strong>{agent.name}</strong>
      </div>
      <div className="agent-conversation-scroll">
        {cursor && <button type="button" className="agent-load-older" onClick={() => void load(false)}>加载更早消息</button>}
        {loading && <div className="agent-conversation-empty"><LoaderCircle className="agent-refresh-spin" size={18} />正在读取子代理对话</div>}
        {!loading && ordered.length === 0 && <div className="agent-conversation-empty">这个子代理还没有可展示的对话。</div>}
        {ordered.map((entry) => {
          const message = messages[entry.index];
          const role = message?.role ?? entry.role;
          return (
            <article key={`${agent.agentId}-${entry.index}`} className={`agent-message agent-message-${role}`}>
              <div className="agent-message-role">{role === "user" ? "你" : role === "assistant" ? agent.name : role}</div>
              <pre>{contentText(message?.content)}</pre>
            </article>
          );
        })}
      </div>
      {error && <div className="agent-conversation-error" role="alert">{error}</div>}
      <form className="agent-composer" onSubmit={(event) => { event.preventDefault(); void send(); }}>
        <textarea
          aria-label={`发送给 ${agent.name}`}
          value={draft}
          onChange={(event) => setDraft(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter" && (event.metaKey || event.ctrlKey)) { event.preventDefault(); void send(); }
          }}
          placeholder={`继续和 ${agent.name} 对话…`}
          rows={2}
          disabled={sending}
        />
        <button type="submit" className="agent-send" disabled={sending || !draft.trim()} aria-label={`发送给 ${agent.name}`}>
          {sending ? <LoaderCircle size={16} className="agent-refresh-spin" /> : <ArrowUp size={17} />}
        </button>
      </form>
      <small className="agent-composer-hint">Ctrl/Cmd + Enter 发送</small>
    </section>
  );
}
