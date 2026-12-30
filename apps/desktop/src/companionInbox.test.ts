// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  ATTENTION_INBOX_STORAGE_KEY,
  getAttentionItems,
  getSummary,
  markAllRead,
  markRead,
  resolveAttention,
  recordAttentionItem,
  snooze,
} from "./companionInbox";

const input = (eventKey: string, overrides: Record<string, unknown> = {}) => ({
  host: null,
  sessionId: "session-1",
  kind: "completed" as const,
  eventKey,
  title: "整理周报",
  detail: "任务已完成",
  ...overrides,
});

beforeEach(() => {
  localStorage.clear();
  vi.restoreAllMocks();
});

describe("companion inbox", () => {
  it("persists valid items and dedupes by scoped event key, not title", () => {
    expect(recordAttentionItem(input("cursor:1"))).toMatchObject({ ok: true });
    expect(recordAttentionItem(input("cursor:1"))).toMatchObject({ ok: true, duplicate: true });
    expect(recordAttentionItem(input("cursor:2"))).toMatchObject({ ok: true });
    expect(recordAttentionItem(input("cursor:1", { host: "remote" }))).toMatchObject({ ok: true });
    expect(getAttentionItems().total).toBe(3);
    expect(JSON.parse(localStorage.getItem(ATTENTION_INBOX_STORAGE_KEY)!).items).toHaveLength(3);
  });

  it("keeps tombstones when read and snoozed", () => {
    const created = recordAttentionItem(input("e1"));
    const id = created.item!.id;
    expect(markRead(id).ok).toBe(true);
    expect(getSummary()).toMatchObject({ total: 1, unread: 0, read: 1 });
    expect(snooze(id, Date.now() + 60_000).ok).toBe(true);
    expect(getSummary()).toMatchObject({ total: 1, unread: 0, read: 0, snoozed: 1 });
    expect(getAttentionItems().items[0].id).toBe(id);
  });

  it("reports malformed and unavailable storage clearly", () => {
    localStorage.setItem(ATTENTION_INBOX_STORAGE_KEY, "{broken");
    expect(getAttentionItems().error).toMatch(/无法解析/);
    localStorage.clear();
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => { throw new Error("quota"); });
    expect(recordAttentionItem(input("e2"))).toMatchObject({ ok: false, error: expect.stringContaining("无法保存") });
  });

  it("supports pagination without dropping older records", () => {
    recordAttentionItem(input("old", { createdAt: 1 }));
    recordAttentionItem(input("new", { createdAt: 2 }));
    expect(getAttentionItems({ offset: 0, limit: 1 })).toMatchObject({ total: 2, hasMore: true, items: [{ eventKey: "new" }] });
    expect(getAttentionItems({ offset: 1, limit: 1 }).items[0].eventKey).toBe("old");
  });

  it("marks every unread item read in one operation, beyond the visible page", () => {
    for (let index = 0; index < 120; index += 1) {
      recordAttentionItem(input(`bulk:${index}`, { createdAt: index }));
    }
    recordAttentionItem(input("already-read", { state: "read" }));

    expect(markAllRead()).toBe(120);
    expect(getSummary()).toMatchObject({ total: 121, unread: 0, read: 121, snoozed: 0 });
    expect(getAttentionItems({ limit: 200 }).items.every((item) => item.state === "read")).toBe(true);
  });
});

describe("resolution from other windows", () => {
  beforeEach(() => localStorage.clear());
  it("settles a resolved request and a viewed session without touching other hosts", () => {
    recordAttentionItem({ host: null, sessionId: "s", kind: "approval", eventKey: "approval:a1", title: "t", detail: "" });
    recordAttentionItem({ host: null, sessionId: "s", kind: "completed", eventKey: "turn:1", title: "t", detail: "" });
    recordAttentionItem({ host: "ssh", sessionId: "s", kind: "completed", eventKey: "turn:1", title: "t", detail: "" });
    expect(resolveAttention({ host: null, eventKey: "approval:a1" })).toBe(1);
    expect(resolveAttention({ host: null, sessionId: "s", kinds: ["completed", "failed"] })).toBe(1);
    expect(getSummary({ host: null }).unread).toBe(0);
    expect(getSummary({ host: "ssh" }).unread).toBe(1);
    expect(resolveAttention({ host: null, sessionId: "s" })).toBe(0);
  });
});
