import { AudioLines, Check, ChevronRight, Image, Music, Video } from "lucide-react";
import { useState, type ReactNode } from "react";
import { groupModelIds, modelProvider, type ModelPickerCategory, type ModelProvider } from "../modelPickerCatalog";
import { ModelProviderIcon } from "./ModelProviderIcon";
import { ModelProviderTabs } from "./ModelProviderTabs";
import {
  MEDIA_MODEL_CATEGORIES,
  mediaModelsForKind,
  type MediaCapabilitiesResult,
  type MediaModelKind,
  type MediaModelPreferences,
} from "../mediaModelCatalog";

export interface SessionMediaModelProps {
  capabilities: MediaCapabilitiesResult | null;
  preferences: MediaModelPreferences | null;
  loading: boolean;
  error: string | null;
  disabled: boolean;
  onRetry: () => void;
  onSelect: (kind: MediaModelKind, id: string) => void;
}

export function SessionMediaModelList({
  kind,
  query = "",
  provider,
  ...props
}: SessionMediaModelProps & { kind: MediaModelKind; query?: string; provider?: ModelProvider }) {
  const label = MEDIA_MODEL_CATEGORIES.find((item) => item.kind === kind)!.label;
  const models = mediaModelsForKind(props.capabilities, kind, query)
    .filter((id) => !provider || modelProvider(id) === provider);
  return (
    <div className="model-picker-media-list" role="listbox" aria-label={`${label}模型`}>
      {models.map((id) => (
        <button
          key={id}
          type="button"
          role="option"
          aria-label={id}
          aria-selected={props.preferences?.[kind] === id}
          disabled={props.disabled || props.loading || !!props.error}
          onClick={() => props.onSelect(kind, id)}
        >
          <ModelProviderIcon provider={modelProvider(id)} />
          <span title={id}>{id}</span>
          {props.preferences?.[kind] === id && <Check size={15} aria-hidden="true" />}
        </button>
      ))}
      {!models.length && <p className="model-picker-status">没有匹配的{label}模型</p>}
    </div>
  );
}

export function SessionMediaModelCatalog({
  kind,
  query = "",
  onQuery,
  children,
  ...props
}: SessionMediaModelProps & {
  kind: MediaModelKind;
  query?: string;
  onQuery?: (query: string) => void;
  children?: ReactNode;
}) {
  const [category, setCategory] = useState<ModelPickerCategory | "all">("all");
  const groups = groupModelIds(mediaModelsForKind(props.capabilities, kind));
  const activeCategory = groups.find((group) => group.category === category)?.category ?? "all";
  return (
    <>
      <ModelProviderTabs
        groups={groups}
        category={activeCategory}
        query={query}
        onCategory={(value) => {
          setCategory(value);
          onQuery?.("");
        }}
      />
      {children}
      <SessionMediaModelList
        {...props}
        kind={kind}
        query={query}
        provider={query || activeCategory === "all" ? undefined : activeCategory}
      />
    </>
  );
}

/** Media defaults share the same entries on desktop and in the touch dialog. */
export function SessionMediaModels({
  activeKind,
  onKind,
  inline = false,
  ...props
}: SessionMediaModelProps & {
  activeKind: MediaModelKind | null;
  onKind: (kind: MediaModelKind | null) => void;
  inline?: boolean;
}) {
  if (props.loading)
    return (
      <p className="model-picker-status" role="status">
        正在读取多模态模型
      </p>
    );
  if (props.error)
    return (
      <div className="model-picker-status" role="alert">
        读取失败
        <button type="button" className="ghost" onClick={props.onRetry}>
          重试
        </button>
      </div>
    );
  if (!props.preferences) return null;
  return (
    <div className="model-picker-media-options">
      {MEDIA_MODEL_CATEGORIES.map((item) => {
        const Icon =
          item.kind === "image" ? Image : item.kind === "video" ? Video : item.kind === "speech" ? AudioLines : Music;
        const expanded = activeKind === item.kind;
        const disabled = props.disabled || !mediaModelsForKind(props.capabilities, item.kind).length;
        const expand = () => {
          if (!disabled) onKind(item.kind);
        };
        return (
          <div className="model-picker-media-kind" key={item.kind}>
            <button
              type="button"
              className="model-picker-media-current"
              aria-label={item.label}
              aria-haspopup={inline ? "listbox" : "dialog"}
              aria-expanded={expanded}
              disabled={disabled}
              onKeyDown={(event) => {
                if (event.key === "ArrowRight") {
                  event.preventDefault();
                  expand();
                }
              }}
              onClick={() => onKind(inline && expanded ? null : item.kind)}
            >
              <Icon size={17} aria-hidden="true" />
              <span className="model-picker-media-label">{item.label}</span>
              <ModelProviderIcon provider={modelProvider(props.preferences![item.kind])} />
              <span className="model-picker-media-name" title={props.preferences![item.kind]}>
                {props.preferences![item.kind]}
              </span>
              <span className="model-picker-media-default">默认</span>
              <ChevronRight size={15} aria-hidden="true" />
            </button>
            {inline && expanded && <SessionMediaModelCatalog {...props} kind={item.kind} />}
          </div>
        );
      })}
    </div>
  );
}
