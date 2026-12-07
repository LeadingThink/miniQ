import { Capacitor, CapacitorHttp } from "@capacitor/core";
import type { RpcClient } from "./rpc";

export const MODEL_INTELLIGENCE_ENDPOINT = "https://oneapi.zaiwenai.com/v1/models/details";
export const MODEL_INTELLIGENCE_DEV_PREFIX = "/__miniq_intelligence_api";
export type ModelIntelligence = { score: number; version: string | null; description: string | null; indexId?: string | null; updatedAt?: number | null };
export type ModelIntelligenceResult = { models: Record<string, ModelIntelligence> };

/** The public API contains descriptions with UTF-8 bytes stored as Latin-1 characters. */
export function normalizeIntelligenceDescription(description: string): string {
  return description.replace(/(?:[\u00c2-\u00df][\u0080-\u00bf]|[\u00e0-\u00ef][\u0080-\u00bf]{2}|[\u00f0-\u00f4][\u0080-\u00bf]{3})+/g, (encoded) => {
    const bytes = Uint8Array.from(encoded, (character) => character.charCodeAt(0));
    try {
      return new TextDecoder("utf-8", { fatal: true }).decode(bytes);
    } catch {
      return encoded;
    }
  });
}

/** Highest intelligence first; keep ties and unscored models in catalog order. */
export function sortModelsByIntelligence(models: readonly string[], metrics?: Record<string, ModelIntelligence>): string[] {
  const score = (id: string) => {
    const value = metrics?.[id]?.score;
    return typeof value === "number" && Number.isFinite(value) && value >= 0 ? value : -1;
  };
  return [...models].sort((a, b) => score(b) - score(a));
}

/** Public metadata only: never send account cookies or model API keys. */
export async function loadModelIntelligence(
  client?: RpcClient,
  rpcOptions: { signal?: AbortSignal } = {},
): Promise<ModelIntelligenceResult> {
  if (client) return client.call<ModelIntelligenceResult>("model.intelligence", undefined, rpcOptions);
  const models: Record<string, ModelIntelligence> = Object.create(null);
  const seen = new Set<string>();
  let total: number | undefined;
  const signal = AbortSignal.timeout(60_000);
  for (let page = 1; ; page++) {
    signal.throwIfAborted();
    const url = new URL(MODEL_INTELLIGENCE_ENDPOINT);
    url.search = new URLSearchParams({ page: String(page), page_size: "48", keyword: "", provider: "", model_type: "chat", sort_by: "name", sort_order: "asc" }).toString();
    let body: unknown;
    if (Capacitor.isNativePlatform()) {
      const response = await CapacitorHttp.get({ url: url.href, connectTimeout: 15_000, readTimeout: 15_000, responseType: "json", disableRedirects: true });
      if (response.status < 200 || response.status >= 300) throw new Error("智能分接口请求失败");
      body = response.data;
    } else {
      const endpoint = import.meta.env.DEV ? `${MODEL_INTELLIGENCE_DEV_PREFIX}/models/details${url.search}` : url.href;
      const response = await fetch(endpoint, { signal, credentials: "omit", redirect: "error" });
      if (!response.ok) throw new Error("智能分接口请求失败");
      body = await response.json();
    }
    signal.throwIfAborted();
    const payload = body as { code?: unknown; data?: { total?: unknown; models?: unknown } } | null;
    const data = payload?.data;
    if (payload?.code !== "0" || !data || !Number.isSafeInteger(data.total) || (data.total as number) < 0 || !Array.isArray(data.models)) throw new Error("智能分接口数据无效");
    if (total !== undefined && total !== data.total) throw new Error("智能分目录在分页中发生变化");
    total = data.total as number;
    if (data.models.length > 48 || (!data.models.length && seen.size < total)) throw new Error("智能分目录不完整");
    for (const row of data.models) {
      if (!row || typeof row.model_id !== "string" || !row.model_id.trim() || seen.has(row.model_id)) throw new Error("智能分模型 ID 无效或重复");
      seen.add(row.model_id);
      const score = row.aa_intelligence_index;
      if (typeof score === "number" && Number.isFinite(score) && score >= 0) {
        models[row.model_id] = { score, version: typeof row.aa_index_version === "string" ? row.aa_index_version : null, description: typeof row.aa_intelligence_desc === "string" ? row.aa_intelligence_desc : null, indexId: typeof row.aa_index_id === "string" ? row.aa_index_id : null, updatedAt: typeof row.aa_updated_at === "number" ? row.aa_updated_at : null };
      }
    }
    if (seen.size > total) throw new Error("智能分目录超出总数");
    if (seen.size === total) return { models };
  }
}
