import { Check, ChevronDown, Cpu, RefreshCw } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import {
  DEFAULT_MODEL_SETTINGS,
  DEFAULT_MODEL_ID,
  EFFORT_LABELS,
  filterModelIds,
  modelControlLabel,
  type ModelDescription,
  type ReasoningEffort,
} from "../modelSelection";
import type { RpcClient } from "../rpc";
import type { ModelPerformanceResult } from "../modelPerformance";
import type { useSessionModel } from "../hooks/useSessionModel";
import { useModelIntelligence } from "../hooks/useModelIntelligence";
import { sortModelsByIntelligence } from "../modelIntelligence";
import { SessionModelSurface } from "./SessionModelSurface";
import { SessionModelDesktopPicker } from "./SessionModelDesktopPicker";
import { SessionModelMobilePicker } from "./SessionModelMobilePicker";
import { SessionMediaModels } from "./SessionMediaModels";
import {
  mediaModelsForKind,
  type MediaCapabilitiesResult,
  type MediaModelKind,
  type MediaModelPreferences,
} from "../mediaModelCatalog";

const MODEL_DIALOG_QUERY = "(max-width: 720px), (pointer: coarse)";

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
  const [desktopKind, setDesktopKind] = useState<"agent" | MediaModelKind | null>(null);
  const catalogOpen = open && (mobile || desktopKind === "agent");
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
  const [selectedModel, setSelectedModel] = useState("");
  const [hovered, setHovered] = useState("");
  const [selectedEffort, setSelectedEffort] = useState<ReasoningEffort | null>(null);
  const [description, setDescription] = useState<ModelDescription | null>(null);
  const [descriptionError, setDescriptionError] = useState<string | null>(null);
  const [descriptionFor, setDescriptionFor] = useState("");
  const [descriptionLoading, setDescriptionLoading] = useState(false);
  const [attempt, setAttempt] = useState(0);
  const rootRef = useRef<HTMLDivElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);
  const triggerRef = useRef<HTMLButtonElement>(null);
  const descriptions = useRef(new Map<string, ModelDescription>());
  const [popoverMaxHeight, setPopoverMaxHeight] = useState<number | null>(null);
  const disabled = busy || model.pending || !model.ready;

  const closeSubmenu = () => {
    setHovered("");
    setEditingMediaKind(null);
    setDesktopKind(null);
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

  useLayoutEffect(() => {
    if (!open || mobile) {
      setPopoverMaxHeight(null);
      return;
    }
    const updatePopoverHeight = () => {
      const trigger = triggerRef.current;
      if (!trigger) return;
      const bounds = trigger.getBoundingClientRect();
      const availableHeight = placement === "below" ? window.innerHeight - bounds.bottom - 26 : bounds.top - 26;
      setPopoverMaxHeight(Math.max(160, Math.floor(availableHeight)));
    };
    updatePopoverHeight();
    window.addEventListener("resize", updatePopoverHeight);
    return () => window.removeEventListener("resize", updatePopoverHeight);
  }, [open, placement, mobile]);

  useEffect(() => {
    setSelectedModel(model.settings.model ?? model.effective?.model ?? "");
    setSelectedEffort(model.settings.reasoningEffort ?? model.effective?.reasoningEffort ?? null);
  }, [model.settings.model, model.settings.reasoningEffort, model.effective?.model, model.effective?.reasoningEffort]);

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

  // Model descriptions are cached while previewing reasoning levels in the catalog.
  const describeTarget = catalogOpen && (!mobile || hovered) ? hovered || selectedModel : "";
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

  const applySelection = async (id: string | null, effort: ReasoningEffort | null) => {
    if (disabled || (id !== null && (loading || catalogError || !models.includes(id)))) return;
    try {
      await model.update({ ...model.settings, model: id, apiProtocol: "auto", reasoningEffort: effort });
      setSelectedModel(id ?? "");
      setSelectedEffort(effort);
      setQuery("");
      setOpen(false);
    } catch {
      /* The model hook exposes the save error. */
    }
  };
  const restoreDefault = async () => {
    if (disabled) return;
    try {
      await model.update({
        ...DEFAULT_MODEL_SETTINGS,
        model: DEFAULT_MODEL_ID,
      });
      setSelectedModel(DEFAULT_MODEL_ID);
      setSelectedEffort(null);
      setQuery("");
      setOpen(false);
    } catch {
      /* The model hook exposes the save error. */
    }
  };
  const currentModel = model.settings.model ?? model.effective?.model ?? "";
  const currentEffort = model.settings.reasoningEffort ?? model.effective?.reasoningEffort ?? null;
  const currentLabel = modelControlLabel(model.settings, model.effective);
  const displayModel = open ? selectedModel : currentLabel.model;
  const displayEffort = open
    ? selectedEffort
      ? EFFORT_LABELS[selectedEffort]
      : selectedModel === DEFAULT_MODEL_ID
        ? "默认"
        : null
    : currentLabel.effort;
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
  const selectEffort = (id: string, effort: ReasoningEffort | null) => {
    if (mobile) setSelectedEffort(effort);
    else void applySelection(id, effort);
  };

  const effortList = (id: string) => (
    <div className="model-picker-effort-options" role="group" aria-label="思考强度档位">
      <button
        type="button"
        aria-pressed={id !== selectedModel || selectedEffort === null}
        disabled={disabled}
        onClick={() => selectEffort(id, null)}
      >
        默认
      </button>
      {effortOptions.map((effort) => (
        <button
          key={effort}
          type="button"
          aria-pressed={id === selectedModel && selectedEffort === effort}
          disabled={disabled}
          onClick={() => selectEffort(id, effort)}
        >
          {EFFORT_LABELS[effort]}
          {id === selectedModel && selectedEffort === effort && <Check size={12} aria-hidden="true" />}
        </button>
      ))}
    </div>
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
      effortList(hovered || selectedModel)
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
          const startingModel = model.settings.model ?? model.effective?.model ?? "";
          setSelectedModel(startingModel);
          setSelectedEffort(model.settings.reasoningEffort ?? model.effective?.reasoningEffort ?? null);
        }}
      >
        <Cpu size={14} />
        <span className="model-trigger-name">{displayModel}</span>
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
          desktopWidth={desktopKind ? 973 : 320}
          trigger={triggerRef}
          placement={placement}
          onClose={() => setOpen(false)}
        >
          {!mobile ? (
            <div ref={panelRef}>
              <SessionModelDesktopPicker
                kind={desktopKind}
                onKind={(kind) => {
                  if (kind !== desktopKind) {
                    setDesktopKind(kind);
                    setQuery("");
                    setHovered("");
                  }
                }}
                models={orderedModels}
                selectedModel={selectedModel}
                previewModel={hovered || selectedModel}
                query={query}
                onQuery={setQuery}
                disabled={disabled}
                pending={model.pending}
                loading={loading}
                error={catalogError}
                onRetry={() => setAttempt((value) => value + 1)}
                onPreview={setHovered}
                onSelect={(id) => void applySelection(id, id === currentModel ? currentEffort : null)}
                performance={performance}
                intelligence={intelligence}
                effort={effortState}
                media={mediaProps}
                onClose={() => setOpen(false)}
                onRestore={() => void restoreDefault()}
                modelError={modelError}
                maxHeight={popoverMaxHeight}
              />
            </div>
          ) : (
            <SessionModelMobilePicker
              ref={panelRef}
              models={visibleModels}
              selectedModel={selectedModel}
              expandedModel={hovered}
              query={query}
              onQuery={(value) => {
                setQuery(value);
                closeSubmenu();
              }}
              disabled={disabled}
              pending={model.pending}
              loading={loading}
              error={catalogError}
              intelligence={intelligence}
              performance={performance}
              effort={effortState}
              media={mediaState}
              modelError={modelError}
              onClose={() => setOpen(false)}
              onCollapse={closeSubmenu}
              onSelect={(id) => {
                closeSubmenu();
                // Defer saving until Done; keep the effort when reselecting a model.
                const effort = id === currentModel ? currentEffort : null;
                setSelectedEffort(id === selectedModel ? selectedEffort : effort);
                setSelectedModel(id);
                setHovered(id);
              }}
              onRetry={() => setAttempt((value) => value + 1)}
              onRestore={() => void restoreDefault()}
              onDone={() => void applySelection(selectedModel, selectedEffort)}
            />
          )}
        </SessionModelSurface>
      )}
    </div>
  );
}
