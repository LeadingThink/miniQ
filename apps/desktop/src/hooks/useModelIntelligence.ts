import { useEffect, useState } from "react";
import { loadModelIntelligence, type ModelIntelligenceResult } from "../modelIntelligence";
import type { RpcClient } from "../rpc";

export function useModelIntelligence(open: boolean, client?: RpcClient) {
  const [result, setResult] = useState<ModelIntelligenceResult | null>(null);
  const [status, setStatus] = useState<"loading" | "ready" | "error">("loading");
  useEffect(() => {
    if (!open) return;
    let stale = false;
    const controller = new AbortController();
    setResult(null);
    setStatus("loading");
    void loadModelIntelligence(client, { signal: controller.signal })
      .then((value) => {
        if (!stale) {
          setResult(value);
          setStatus("ready");
        }
      })
      .catch(() => {
        if (!stale) setStatus("error");
      });
    return () => {
      stale = true;
      controller.abort();
    };
  }, [open, client]);
  return { models: result?.models, status };
}
