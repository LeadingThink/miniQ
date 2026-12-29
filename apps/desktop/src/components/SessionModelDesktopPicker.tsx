import {
  Check,
  RefreshCw,
  Search,
  Star,
  X,
} from "lucide-react";
import { useRef, useState, type ReactNode } from "react";
import { filterModelIds, type AgentRole } from "../modelSelection";
import {
  groupModelIds,
  modelProvider,
  readFavoriteModelIds,
  writeFavoriteModelIds,
  type ModelPickerCategory,
} from "../modelPickerCatalog";
import { MEDIA_MODEL_CATEGORIES, type MediaModelKind } from "../mediaModelCatalog";
import type { ModelPerformanceResult } from "../modelPerformance";
import type { useModelIntelligence } from "../hooks/useModelIntelligence";
import { ModelIntelligenceBadge } from "./ModelIntelligenceBadge";
import { ModelPerformanceIndicator } from "./ModelPerformanceIndicator";
import { ModelRankingLink } from "./ModelRankingLink";
import { SessionMediaModels, SessionMediaModelCatalog, type SessionMediaModelProps } from "./SessionMediaModels";
import { ModelProviderIcon } from "./ModelProviderIcon";
import { ModelProviderTabs } from "./ModelProviderTabs";
import "./SessionModelDesktopPicker.css";

import { AGENT_LABELS } from "./AgentModelRows";

interface Props {
  kind: AgentRole | MediaModelKind | null;
  onKind: (kind: AgentRole | MediaModelKind | null) => void;
  models: string[];
  selectedModel: string;
  agentRows: ReactNode;
  action: ReactNode;
  role: AgentRole;
  query: string;
  onQuery: (query: string) => void;
  disabled: boolean;
  pending: boolean;
  loading: boolean;
  error: string | null;
  onRetry: () => void;
  onSelect: (id: string) => void;
  performance: ModelPerformanceResult | null;
  intelligence: ReturnType<typeof useModelIntelligence>;
  effort: ReactNode;
  media: SessionMediaModelProps;
  onClose: () => void;
  onRestore: () => void;
  modelError: ReactNode;
}

function PrimaryPicker(props: Props) {
  return (
    <div
      className="session-model-popover model-picker-primary"
      aria-busy={props.pending}
    >
      {props.agentRows}
      <div className="model-picker-section-title">多模态模型</div>
      <SessionMediaModels
        {...props.media}
        activeKind={(props.kind === "main" || props.kind === "subagent") ? null : props.kind}
        onKind={(kind) => props.onKind(kind)}
      />
      {props.modelError}
      <footer>
        <button type="button" className="ghost" disabled={props.disabled} onClick={props.onRestore}>
          <RefreshCw size={14} />
          恢复默认
        </button>
        <button type="button" className="icon-button" aria-label="关闭模型选择" onClick={props.onClose}>
          <X size={15} />
        </button>
      </footer>
    </div>
  );
}

function DesktopModelList(
  props: Props & {
    displayed: string[];
    category: ModelPickerCategory | "all";
    favorites: string[];
    toggleFavorite: (id: string) => void;
  },
) {
  const { displayed, category, favorites, toggleFavorite } = props;
  return (
    <div className="model-picker-list" role="listbox" aria-label={AGENT_LABELS[props.role] + " 模型列表"}>
      {displayed.map((id) => (
        <div key={id} className={`model-picker-row${id === props.selectedModel ? " selected" : ""}`}>
          <div
            role="option"
            aria-label={id}
            aria-selected={id === props.selectedModel}
            aria-disabled={props.disabled}
            tabIndex={props.disabled ? -1 : 0}
            title={id}
            onKeyDown={(event) => {
              if (
                !props.disabled &&
                event.target === event.currentTarget &&
                (event.key === "Enter" || event.key === " ")
              ) {
                event.preventDefault();
                props.onSelect(id);
              }
            }}
            onClick={() => {
              if (!props.disabled) props.onSelect(id);
            }}
          >
            <ModelProviderIcon provider={modelProvider(id)} />
            <span className="model-picker-hover-target">
              <span className="model-picker-name">{id}</span>
              <ModelIntelligenceBadge metric={props.intelligence.models?.[id]} status={props.intelligence.status} />
              <ModelPerformanceIndicator modelId={id} metric={props.performance?.models?.[id]} />
            </span>
            {id === props.selectedModel && <Check size={13} aria-hidden="true" />}
          </div>
          <button
            type="button"
            className="model-picker-favorite"
            aria-label={`${favorites.includes(id) ? "取消收藏" : "收藏"} ${id}`}
            aria-pressed={favorites.includes(id)}
            title="收藏模型"
            onClick={() => toggleFavorite(id)}
          >
            <Star size={13} fill={favorites.includes(id) ? "currentColor" : "none"} />
          </button>
        </div>
      ))}
      {!props.loading && !props.error && !displayed.length && (
        <p className="model-picker-status">
          {category === "favorites" && !props.query ? "还没有收藏模型" : "没有匹配的文本模型"}
        </p>
      )}
    </div>
  );
}

function DesktopCatalog(
  props: Props & {
    category: ModelPickerCategory | "all";
    displayed: string[];
    favorites: string[];
    toggleFavorite: (id: string) => void;
    onCategory: (value: ModelPickerCategory | "all") => void;
  },
) {
  const { kind } = props;
  const isAgent = kind === "main" || kind === "subagent";
  const search = (
    <div className="model-picker-search">
      <Search size={14} aria-hidden="true" />
      <input
        aria-label="模型 ID"
        value={props.query}
        placeholder="搜索模型…"
        disabled={props.disabled}
        spellCheck={false}
        onChange={(event) => props.onQuery(event.target.value)}
      />
    </div>
  );
  return (
    <section
      className="session-model-popover model-picker-catalog"
      aria-label={
        isAgent
          ? AGENT_LABELS[props.role] + " 模型选择"
          : `${MEDIA_MODEL_CATEGORIES.find((item) => item.kind === props.kind)!.label}模型选择`
      }
    >
      {isAgent && (
        <ModelProviderTabs
          showFavorites
          groups={groupModelIds(props.models)}
          category={props.category}
          query={props.query}
          onCategory={props.onCategory}
        />
      )}
      {isAgent && search}
      {isAgent ? (
        <>
          {props.loading && (
            <p role="status" className="model-picker-status">
              正在读取模型列表
            </p>
          )}
          {props.error && (
            <div role="alert" className="model-picker-status">
              {props.error}
              <button type="button" aria-label="重试模型列表" onClick={props.onRetry}>
                <RefreshCw size={14} />
              </button>
            </div>
          )}
          <DesktopModelList {...props} />
          <div className="model-picker-reasoning" role="group" aria-label="模型设置">
            <div className="model-picker-section-title" title={props.selectedModel}>
              {AGENT_LABELS[props.role]} · {props.selectedModel} · 思考强度
            </div>
            {props.effort}
          </div>
        </>
      ) : (
        <SessionMediaModelCatalog
          key={props.kind}
          {...props.media}
          kind={kind!}
          query={props.query}
          onQuery={props.onQuery}
        >
          {search}
        </SessionMediaModelCatalog>
      )}
      <footer>
        <ModelRankingLink />
        {isAgent && props.action}
      </footer>
    </section>
  );
}

export function SessionModelDesktopPicker(props: Props) {
  const [categories, setCategories] = useState<Partial<Record<AgentRole, ModelPickerCategory | "all">>>({});
  const category = categories[props.role] ?? modelProvider(props.selectedModel);
  const [favorites, setFavorites] = useState(() => readFavoriteModelIds(window.localStorage));
  const root = useRef<HTMLDivElement>(null);
  const groups = groupModelIds(props.models);
  const activeCategory =
    category === "favorites" || groups.some((group) => group.category === category) ? category : "all";
  const filtered = filterModelIds(props.models, props.query);
  const displayed =
    props.query || activeCategory === "all"
      ? filtered
      : activeCategory === "favorites"
        ? filtered.filter((id) => favorites.includes(id))
        : filtered.filter((id) => modelProvider(id) === activeCategory);
  const toggleFavorite = (id: string) => {
    const next = favorites.includes(id) ? favorites.filter((value) => value !== id) : [...favorites, id];
    setFavorites(next);
    writeFavoriteModelIds(window.localStorage, next);
  };
  const closeCatalog = () => {
    const entry = root.current?.querySelector<HTMLButtonElement>('[aria-expanded="true"]');
    props.onKind(null);
    entry?.focus();
  };
  return (
    <div
      ref={root}
      className="model-picker-cascade"
      role="dialog"
      aria-label="选择会话模型"
      aria-busy={props.pending}
      onKeyDown={(event) => {
        if (event.key === "Escape" || (event.key === "ArrowLeft" && !(event.target instanceof HTMLInputElement))) {
          event.preventDefault();
          event.stopPropagation();
          if (props.kind) closeCatalog();
          else props.onClose();
        }
        if (
          event.key === "ArrowRight" &&
          event.target instanceof HTMLButtonElement &&
          event.target.getAttribute("aria-expanded") === "true"
        ) {
          event.preventDefault();
          root.current?.querySelector<HTMLInputElement>(".model-picker-catalog input")?.focus();
        }
      }}
    >
      <PrimaryPicker {...props} />
      {props.kind && (
        <DesktopCatalog
          {...props}
          category={activeCategory}
          displayed={displayed}
          favorites={favorites}
          toggleFavorite={toggleFavorite}
          onCategory={(value) => {
            setCategories({ ...categories, [props.role]: value });
            props.onQuery("");
          }}
        />
      )}
    </div>
  );
}
