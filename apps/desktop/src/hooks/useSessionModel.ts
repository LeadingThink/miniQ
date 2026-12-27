import { useCallback, useEffect, useRef, useState } from "react";
import {
  DEFAULT_MODEL_SETTINGS,
  type SessionModelResult,
  type SessionModelSettings,
} from "../modelSelection";
import type { RpcClient } from "../rpc";
import { RpcResponseError } from "../rpcError";
import { useSessionError } from "./useSessionError";

const MODEL_READ_TIMEOUT_MS = 10_000;

export function useSessionModel(
  client: RpcClient,
  sessionId: string | null,
  workspaceId: string | null = null,
) {
  const [result, setResult] = useState<SessionModelResult>({
    settings: DEFAULT_MODEL_SETTINGS,
    effective: null,
  });
  const [ready, setReady] = useState(false);
  const modelContext = sessionId
    ? `session:${sessionId}`
    : `workspace:${workspaceId ?? ""}`;
  const [loadedContext, setLoadedContext] = useState<string | undefined>();
  const currentContext = useRef(modelContext);
  currentContext.current = modelContext;
  const [pending, setPending] = useState(false);
  const [error, setError] = useSessionError(modelContext);
  const generation = useRef(0);
  const updatePending = useRef(false);
  const loadController = useRef<AbortController | null>(null);

  const reload = useCallback(async () => {
    const request = ++generation.current;
    loadController.current?.abort();
    const controller = new AbortController();
    loadController.current = controller;
    let timedOut = false;
    // Cancel only this read. The generic RPC timeout also disconnects a local
    // socket, so a stale read could otherwise restart every startup request.
    const timeout = window.setTimeout(() => {
      timedOut = true;
      controller.abort();
    }, MODEL_READ_TIMEOUT_MS);
    const options = { signal: controller.signal };
    setReady(false);
    setError(null);
    try {
      let next: SessionModelResult;
      if (sessionId) {
        next = await client.call("session.modelGet", { sessionId }, options);
      } else if (workspaceId)
        next = await client.call(
          "workspace.modelGet",
          { workspaceId },
          options,
        );
      else {
        const defaults = await client.call<{
          provider: SessionModelSettings | null;
        }>("settings.get", undefined, options);
        next = {
          settings: {
            ...DEFAULT_MODEL_SETTINGS,
            subagentModel: defaults.provider?.subagentModel,
            subagentReasoningEffort: defaults.provider?.subagentReasoningEffort,
          },
          effective: defaults.provider?.model
            ? {
                model: defaults.provider.model,
                apiProtocol: defaults.provider.apiProtocol,
                reasoningEffort: defaults.provider.reasoningEffort ?? null,
              }
            : null,
        };
      }
      if (request !== generation.current) return;
      setResult(next);
      setLoadedContext(modelContext);
      setError(null);
      setReady(true);
    } catch (cause) {
      if (request === generation.current)
        setError(timedOut ? "读取模型配置超时，请重试" : String(cause));
    } finally {
      window.clearTimeout(timeout);
    }
  }, [client, modelContext, sessionId, setError, workspaceId]);

  useEffect(() => {
    if (client.connected) void reload();
    const stopStatus = client.onStatus((connected) => {
      if (connected) void reload();
      else {
        generation.current++;
        loadController.current?.abort();
        setReady(false);
      }
    });
    const stopResync = client.onResync(() => {
      void reload();
    });
    const stopEvents = client.onEvent((event) => {
      if (
        (!sessionId && event.type === "global_model_settings_changed") ||
        (event.type === "model_settings_changed" &&
          event.sessionId === sessionId) ||
        (!sessionId &&
          event.type === "workspace_model_settings_changed" &&
          event.workspaceId === workspaceId)
      )
        void reload();
    });
    return () => {
      generation.current++;
      loadController.current?.abort();
      stopStatus();
      stopResync();
      stopEvents();
    };
  }, [client, reload, sessionId, workspaceId]);

  const update = async (settings: SessionModelSettings) => {
    if (updatePending.current) return;
    if (!ready || loadedContext !== modelContext)
      throw new Error("请等待当前会话的模型配置加载完成");
    updatePending.current = true;
    const request = generation.current;
    setPending(true);
    try {
      const next = await client.call<SessionModelResult>("model.update", {
        ...(sessionId ? { sessionId } : {}),
        settings,
      });
      if (request === generation.current) setResult(next);
      if (currentContext.current === modelContext) setError(null);
    } catch (cause) {
      if (currentContext.current === modelContext) {
        const outdated =
          cause instanceof RpcResponseError &&
          cause.code === -32602 &&
          /unknown field `subagent(Model|ReasoningEffort)`/.test(cause.message);
        setError(
          outdated
            ? "当前 miniQ 后台不支持子 Agent 模型设置。请更新并重启后台后重试。"
            : String(cause),
        );
      }
      throw cause;
    } finally {
      updatePending.current = false;
      setPending(false);
    }
  };
  return {
    ...(loadedContext === modelContext
      ? result
      : { settings: DEFAULT_MODEL_SETTINGS, effective: null }),
    ready: ready && loadedContext === modelContext,
    pending,
    error,
    update,
    reload,
  };
}
