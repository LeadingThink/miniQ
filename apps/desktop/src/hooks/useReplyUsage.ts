import { useEffect, useState } from "react";
import type { RpcClient } from "../rpc";

export interface ReplyUsage {
  models: string[];
  totalTokens: number | null;
  cachedInputTokens: number | null;
  uncachedInputTokens: number | null;
  outputTokens: number | null;
}

export type ReplyUsageResult = ReplyUsage | null | "error";
type UsageByReply = ReadonlyMap<string, ReplyUsageResult>;
const EMPTY: UsageByReply = new Map();
const BATCH_SIZE = 100;

/** Batch only mounted replies and retain their results as the timeline scrolls. */
export function useReplyUsage(client: RpcClient | undefined, sessionId: string | null | undefined, replyIds: string[]) {
  const [cache, setCache] = useState<{ client: RpcClient; sessionId: string; usage: UsageByReply }>();
  const usage = cache && cache.client === client && cache.sessionId === sessionId ? cache.usage : EMPTY;
  const missingKey = JSON.stringify([...new Set(replyIds)].filter((id) => !usage.has(id)).sort());

  useEffect(() => {
    if (!client || !sessionId || missingKey === "[]") return;
    const request = new AbortController();
    const ids: string[] = JSON.parse(missingKey);
    async function load() {
      const results = new Map<string, ReplyUsageResult>();
      for (let offset = 0; offset < ids.length && !request.signal.aborted; offset += BATCH_SIZE) {
        const replyIds = ids.slice(offset, offset + BATCH_SIZE);
        try {
          const batch = await client!.call<Record<string, ReplyUsage>>("session.replyUsage", { sessionId, replyIds }, { signal: request.signal });
          for (const id of replyIds) results.set(id, Object.hasOwn(batch, id) ? batch[id] : null);
        } catch {
          for (const id of replyIds) results.set(id, "error");
        }
      }
      if (request.signal.aborted) return;
      setCache((previous) => {
        const current = previous && previous.client === client && previous.sessionId === sessionId ? previous.usage : EMPTY;
        return { client: client!, sessionId: sessionId!, usage: new Map([...current, ...results]) };
      });
    }
    void load();
    return () => request.abort();
  }, [client, sessionId, missingKey]);

  return usage;
}
