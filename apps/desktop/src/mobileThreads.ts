import { useState } from "react";
import { readDraft, storeDraft } from "./composerDraft";
import { MOBILE_CHAT_STORAGE_KEY, mobileMessageText, readMobileChat } from "./mobileChatData";

const indexKey = "miniq.mobile.threads.v1";
const memoryKey = "miniq.mobile.preferences.v1";
const original = { id: "original", name: "" };
export type Thread = typeof original;
export const messageKey = (id: string) => id === original.id ? MOBILE_CHAT_STORAGE_KEY : `${MOBILE_CHAT_STORAGE_KEY}.${id}`;
export const draftKey = (id: string) => id === original.id ? "mobile-chat" : `mobile-chat.${id}`;

function loadIndex(): Thread[] {
  try {
    const rows: unknown = JSON.parse(localStorage.getItem(indexKey) ?? "null");
    if (Array.isArray(rows) && rows.length && rows.every(row => row && typeof row.id === "string"
      && /^(original|[\da-f-]{36})$/.test(row.id) && typeof row.name === "string")
      && new Set(rows.map(row => row.id)).size === rows.length) return rows;
  } catch { /* The original chat remains accessible without storage. */ }
  return [original];
}

export function threadLabel(thread: Thread) {
  if (thread.name) return thread.name;
  const question = readMobileChat(messageKey(thread.id)).find(item => item.role === "user");
  return question ? mobileMessageText(question.content).trim() || "附件问答" : readDraft(draftKey(thread.id)) || "新对话";
}

export function useMobileThreads() {
  // The first item is the active thread. Switching writes only metadata, never copies media.
  const [threads, setThreads] = useState(loadIndex);
  const [memory, setMemory] = useState(() => {
    try { return localStorage.getItem(memoryKey) ?? ""; } catch { return ""; }
  });
  const [error, setError] = useState("");
  function save(action: () => void) {
    try { action(); setError(""); return true; }
    catch { setError("本机存储不可用，请检查可用空间后重试。"); return false; }
  }
  function update(next: Thread[]) {
    localStorage.setItem(indexKey, JSON.stringify(next));
    setThreads(next);
  }
  const fresh = () => ({ id: crypto.randomUUID(), name: "" });
  return {
    threads, current: threads[0], error, memory,
    saveMemory: (value: string) => save(() => {
      if (value) localStorage.setItem(memoryKey, value);
      else localStorage.removeItem(memoryKey);
      setMemory(value);
    }),
    select: (thread?: Thread) => save(() => update([thread ?? fresh(), ...threads.filter(t => t.id !== thread?.id)])),
    rename: (id: string, name: string) => save(() => update(threads.map(t => t.id === id ? { id, name } : t))),
    remove: (id: string) => save(() => {
      const remaining = threads.filter(t => t.id !== id);
      update(remaining.length ? remaining : [fresh()]);
      localStorage.removeItem(messageKey(id));
      storeDraft(draftKey(id), "");
    }),
  };
}
