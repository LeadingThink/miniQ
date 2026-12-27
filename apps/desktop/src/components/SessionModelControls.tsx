import { Check, ChevronDown, ChevronRight, Cpu, RefreshCw } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import {
  DEFAULT_AGENT_MODELS,
  EFFORT_LABELS,
  filterModelIds,
  agentChoices,
  type AgentRole,
  type ModelDescription,
  type SessionModelSettings,
} from "../modelSelection";
import type { RpcClient } from "../rpc";
import type { ModelPerformanceResult } from "../modelPerformance";
import type { useSessionModel } from "../hooks/useSessionModel";
import { useModelIntelligence } from "../hooks/useModelIntelligence";
import { sortModelsByIntelligence } from "../modelIntelligence";
import { AgentModelRows, AGENT_LABELS } from "./AgentModelRows";
import { SessionModelSurface } from "./SessionModelSurface";
import { SessionModelDesktopPicker } from "./SessionModelDesktopPicker";
import { SessionModelMobilePicker } from "./SessionModelMobilePicker";
import { SessionMediaModels } from "./SessionMediaModels";
import { ReasoningEffortSlider } from "./ReasoningEffortSlider";
import {
  mediaModelsForKind,
  type MediaCapabilitiesResult,
  type MediaModelKind,
  type MediaModelPreferences,
} from "../mediaModelCatalog";

const MODEL_DIALOG_QUERY = "(max-width: 720px), (pointer: coarse)";
const DEFAULT_CHOICES = agentChoices(DEFAULT_AGENT_MODELS, null);

function needsModelDialog() {
  return window.matchMedia?.(MODEL_DIALOG_QUERY).matches ?? window.innerWidth <= 720;
}

export function SessionModelControls({
  client,
  model,
  busy,
  sessionId,
  placement = "above",
}: {
  client: RpcClient;
  model: ReturnType<typeof useSessionModel>;
  busy: boolean;
  sessionId?: string | null;
  placement?: "above" | "below";
}) {
  const [open, setOpen] = useState(false);
  const [mobile, setMobile] = useState(needsModelDialog);
  const [kind, setKind] = useState<AgentRole | MediaModelKind | null>(null);
  const role: AgentRole = kind === "subagent" ? "subagent" : "main";
  const catalogOpen = open && (mobile || kind === role);
  const intelligence = useModelIntelligence(catalogOpen, client);
  const [models, setModels] = useState<string[]>([]);
  const [performance, setPerformance] = useState<ModelPerformanceResult | null>(null);
  const [catalogError, setCatalogError] = useState<string | null>(null);
  const [loading, setLoading] = useState(false);
  const [query, setQuery] = useState("");
  const [mediaCapabilities, setMediaCapabilities] = useState<MediaCapabilitiesResult | null>(null);
  const [mediaPreferences, setMediaPreferences] = useState<MediaModelPreferences | null>(null);
  const [mediaLoading, setMediaLoading] = useState(false);
  const [mediaPending, setMediaPending] = useState(false);
  const [mediaError, setMediaError] = useState<string | null>(null);
  const [editingMediaKind, setEditingMediaKind] = useState<MediaModelKind | null>(null);
  const current = agentChoices(model.settings, model.effective);
  const [draft, setDraft] = useState(current);
  const { model: selectedModel, effort: selectedEffort } = draft[role];
  const [expandedModel, setExpandedModel] = useState("");
  const [description, setDescription] = useState<ModelDescription | null>(null);
  const [descriptionError, setDescriptionError] = useState<string | null>(null);
  const [descriptionFor, setDescriptionFor] = useState("");
  const [descriptionLoading, setDescriptionLoading] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const rootRef = useRef<HTMLDivElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const descriptions = useRef(new Map<string, ModelDescription>());
  const disabled = busy || model.pending || !model.ready;

  const closeSubmenu = () => {
    setExpandedModel("");
    setEditingMediaKind(null);
    setKind(null);
  };

  useEffect(() => {
    const media = window.matchMedia?.(MODEL_DIALOG_QUERY);
    const update = () => setMobile(needsModelDialog());
    media?.addEventListener("change", update);
    return () => media?.removeEventListener("change", update);
  }, []);

  useEffect(() => {
    if (busy || !model.ready) setOpen(false);
  }, [busy, model.ready]);

  useEffect(() => {
    if (!open) {
      closeSubmenu();
      return;
    }
    const handleOutsideMouseDown = (event: MouseEvent) => {
      const root = rootRef.current;
      const target = event.target as Node;
      if (root && !root.contains(target) && !panelRef.current?.contains(target)) setOpen(false);
    };
    document.addEventListener("mousedown", handleOutsideMouseDown);
    return () => document.removeEventListener("mousedown", handleOutsideMouseDown);
  }, [open]);

  useEffect(() => {
    if (!catalogOpen) return;
    let stale = false;
    const controller = new AbortController();
    const options = { signal: controller.signal };
    setLoading(true);
    setCatalogError(null);
    setPerformance(null);
    void client
      .call<ModelPerformanceResult>("model.performance", undefined, options)
      .then((result) => {
        if (!stale) setPerformance(result);
      })
      .catch(() => {
        if (!stale) setPerformance(null);
      });
    void client
      .call<{ models: string[] }>("model.list", undefined, options)
      .then((result) => {
        if (stale) return;
        const nextModels = Array.isArray(result.models) ? result.models : [];
        setModels(nextModels);
      })
      .catch((cause) => {
        if (!stale) setCatalogError(String(cause));
      })
      .finally(() => {
        if (!stale) setLoading(false);
      });
    return () => {
      stale = true;
      controller.abort();
    };
  }, [client, catalogOpen, attempt, model.settings.model, model.effective?.model]);

  useEffect(() => {
    if (!open) return;
    let stale = false;
    const controller = new AbortController();
    const options = { signal: controller.signal };
    setMediaLoading(true);
    setMediaError(null);
    void Promise.all([
      client.call<MediaCapabilitiesResult>("media.capabilities", sessionId ? { sessionId } : undefined, options),
      client.call<MediaModelPreferences>("media.preferences.get", undefined, options),
    ])
      .then(([capabilities, preferences]) => {
        if (stale) return;
        setMediaCapabilities(capabilities);
        setMediaPreferences(preferences);
      })
      .catch((cause) => {
        if (!stale) setMediaError(String(cause));
      })
      .finally(() => {
        if (!stale) setMediaLoading(false);
      });
    return () => {
      stale = true;
      controller.abort();
    };
  }, [client, open, attempt, sessionId]);

  // Only an explicit model selection changes the reasoning controls.
  const describeTarget = catalogOpen && (!mobile || expandedModel) ? selectedModel : "";
  useEffect(() => {
    if (!describeTarget) return;
    const cached = descriptions.current.get(describeTarget);
    if (cached) {
      setDescription(cached);
      setDescriptionFor(describeTarget);
      setDescriptionError(null);
      setDescriptionLoading(false);
      return;
    }
    let stale = false;
    const controller = new AbortController();
    setDescriptionLoading(true);
    setDescriptionFor(describeTarget);
    setDescription(null);
    setDescriptionError(null);
    void client
      .call<ModelDescription>(
        "model.describe",
        {
          model: describeTarget,
          apiProtocol: "auto",
        },
        { signal: controller.signal },
      )
      .then((value) => {
        if (!stale) {
          descriptions.current.set(describeTarget, value);
          setDescription(value);
          setDescriptionFor(describeTarget);
        }
      })
      .catch((cause) => {
        if (!stale) setDescriptionError(String(cause));
      })
      .finally(() => {
        if (!stale) setDescriptionLoading(false);
      });
    return () => {
      stale = true;
      controller.abort();
    };
  }, [client, describeTarget, attempt]);

  const save = async (settings: SessionModelSettings) => {
    if (disabled) return;
    try {
      await model.update(settings);
      setOpen(false);
    } catch {
      /* The model hook exposes the save error. */
    }
  };
  const display = open ? draft.main : current.main;
  const displayEffort = display.effort && EFFORT_LABELS[display.effort];
  const orderedModels = sortModelsByIntelligence(models, intelligence.models);
  const visibleModels = filterModelIds(orderedModels, query);
  const applyMediaSelection = async (kind: MediaModelKind, id: string) => {
    const available = mediaModelsForKind(mediaCapabilities, kind);
    if (disabled || mediaPending || mediaLoading || mediaError || !mediaPreferences || !available.includes(id)) return;
    try {
      setMediaPending(true);
      const next = { ...mediaPreferences, [kind]: id };
      const saved = await client.call<MediaModelPreferences>("media.preferences.update", next);
      setMediaPreferences(saved);
      setEditingMediaKind(null);
    } catch (cause) {
      setMediaError(String(cause));
    } finally {
      setMediaPending(false);
    }
  };
  const effortOptions = description?.reasoningEfforts ?? [];
  const selectModel = (id: string) => {
    if (id !== selectedModel) {
      const defaults = DEFAULT_CHOICES[role];
      const effort = id === current[role].model ? current[role].effort : id === defaults.model ? defaults.effort : null;
      setDraft({ ...draft, [role]: { model: id, effort } });
    }
    if (mobile) {
      setEditingMediaKind(null);
      setExpandedModel(id);
    }
  };
  const selectKind = (next: typeof kind, choices = draft) => {
    setKind(next);
    setQuery("");
    setEditingMediaKind(null);
    const agent = next === "main" || next === "subagent";
    setExpandedModel(mobile && agent ? choices[next].model : "");
    if (mobile) panelRef.current?.closest("dialog")?.scrollTo?.(0, 0);
  };
  const missingRole = (choices: typeof draft): AgentRole | null => {
    if (!models.includes(choices.main.model)) return "main";
    if (!models.includes(choices.subagent.model)) return "subagent";
    return null;
  };
  const unavailable = missingRole(draft);
  const missing = role === "main" && unavailable === "subagent" ? null : unavailable;
  const restoreDefaults = () => {
    const missingDefault = missingRole(DEFAULT_CHOICES);
    if (catalogOpen && !loading && !catalogError && !missingDefault) {
      void save(DEFAULT_AGENT_MODELS);
      return;
    }
    setDraft(DEFAULT_CHOICES);
    selectKind(missingDefault ?? "main", DEFAULT_CHOICES);
  };
  const action = (
    <button
      type="button"
      disabled={disabled || loading || !!catalogError || !!missing}
      onClick={() => {
        if (role === "main") selectKind("subagent");
        else void save({
          model: draft.main.model,
          reasoningEffort: draft.main.effort,
          apiProtocol: "auto",
          subagentModel: draft.subagent.model,
          subagentReasoningEffort: draft.subagent.effort,
        });
      }}
    >
      {role === "main" ? <>下一步<ChevronRight size={14} /></> : <><Check size={14} />完成</>}
    </button>
  );

  const effortState =
    descriptionLoading || descriptionFor !== describeTarget ? (
      <p className="model-picker-status" role="status">
        读取档位…
      </p>
    ) : descriptionError ? (
      <div className="model-picker-status" role="alert">
        读取失败
        <button type="button" className="ghost" onClick={() => setAttempt((value) => value + 1)}>
          重试
        </button>
      </div>
    ) : effortOptions.length ? (
      <ReasoningEffortSlider
        options={effortOptions}
        value={selectedEffort}
        disabled={disabled}
        onChange={(effort) => setDraft({ ...draft, [role]: { model: selectedModel, effort } })}
      />
    ) : (
      <p className="model-picker-status">该模型不支持调整</p>
    );

  const mediaProps = {
    capabilities: mediaCapabilities,
    preferences: mediaPreferences,
    loading: mediaLoading,
    error: mediaError,
    disabled: disabled || mediaPending,
    onRetry: () => setAttempt((value) => value + 1),
    onSelect: (kind: MediaModelKind, id: string) => void applyMediaSelection(kind, id),
  };
  const mediaState = (
    <SessionMediaModels {...mediaProps} activeKind={editingMediaKind} onKind={setEditingMediaKind} inline />
  );

  const modelError = model.error && (
    <span role="alert" className="model-error">
      {model.error}
      <button
        type="button"
        className="icon-button"
        aria-label="重新读取模型配置"
        title="重新读取模型配置"
        onClick={() => void model.reload()}
      >
        <RefreshCw size={14} />
      </button>
    </span>
  );

  const picker = {
    role, selectedModel, query, disabled, loading, intelligence, performance, action,
    agentRows: (
      <AgentModelRows
        choices={draft}
        active={mobile || kind === role ? role : null}
        onSelect={selectKind}
        disabled={disabled}
      />
    ),
    error: catalogError,
    pending: model.pending,
    effort: effortState,
    modelError: modelError || (catalogOpen && !loading && !catalogError && missing && (
      <span role="status" className="model-error">{AGENT_LABELS[missing]} 的 {draft[missing].model} 不在模型列表中，请重新选择。</span>
    )),
    onSelect: selectModel,
    onRetry: () => setAttempt((value) => value + 1),
    onClose: () => setOpen(false),
    onRestore: restoreDefaults,
  };

  return (
    <div ref={rootRef} className={`session-model-controls ${placement === "below" ? "popover-below" : ""}`}>
      <button
        type="button"
        className="model-trigger"
        ref={triggerRef}
        disabled={disabled}
        aria-expanded={open}
        aria-haspopup="dialog"
        aria-label="选择模型和思考强度"
        title={busy ? "当前任务结束后可更换模型" : "选择模型和思考强度"}
        onClick={() => {
          const next = !open;
          setOpen(next);
          setQuery("");
          closeSubmenu();
          setDraft(current);
        }}
      >
        <Cpu size={14} />
        <span className="model-trigger-name">{display.model}</span>
        {displayEffort && (
          <>
            <span className="model-trigger-separator" aria-hidden="true">
              ·
            </span>
            <span>{displayEffort}</span>
          </>
        )}
        <ChevronDown size={13} aria-hidden="true" />
      </button>
      {!open && modelError}
      {open && (
        <SessionModelSurface
          mobile={mobile}
          desktopWidth={kind ? 973 : 320}
          trigger={triggerRef}
          placement={placement}
          onClose={() => setOpen(false)}
        >
          {!mobile ? (
            <div ref={panelRef}>
              <SessionModelDesktopPicker
                {...picker}
                kind={kind}
                onKind={selectKind}
                models={orderedModels}
                onQuery={setQuery}
                media={mediaProps}
              />
            </div>
          ) : (
            <SessionModelMobilePicker
              {...picker}
              ref={panelRef}
              models={visibleModels}
              expandedModel={expandedModel}
              onQuery={(value) => {
                setQuery(value);
                setExpandedModel("");
                setEditingMediaKind(null);
              }}
              media={mediaState}
              onCollapse={() => setExpandedModel("")}
            />
          )}
        </SessionModelSurface>
      )}
    </div>
  );
}
