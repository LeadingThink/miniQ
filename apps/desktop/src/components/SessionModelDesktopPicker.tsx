import SiClaude from "@icons-pack/react-simple-icons/icons/SiClaude";
import SiDeepseek from "@icons-pack/react-simple-icons/icons/SiDeepseek";
import SiGooglegemini from "@icons-pack/react-simple-icons/icons/SiGooglegemini";
import SiMeta from "@icons-pack/react-simple-icons/icons/SiMeta";
import SiMinimax from "@icons-pack/react-simple-icons/icons/SiMinimax";
import SiMistralai from "@icons-pack/react-simple-icons/icons/SiMistralai";
import SiMoonshotai from "@icons-pack/react-simple-icons/icons/SiMoonshotai";
import SiQwen from "@icons-pack/react-simple-icons/icons/SiQwen";
import SiX from "@icons-pack/react-simple-icons/icons/SiX";
import {
  Boxes,
  BrainCircuit,
  Check,
  ChevronRight,
  LayoutGrid,
  RefreshCw,
  Search,
  Sparkles,
  Star,
  X,
} from "lucide-react";
import { useRef, useState, type ReactNode } from "react";
import { filterModelIds } from "../modelSelection";
import {
  groupModelIds,
  modelProvider,
  readFavoriteModelIds,
  writeFavoriteModelIds,
  type ModelPickerCategory,
  type ModelProvider,
} from "../modelPickerCatalog";
import { MEDIA_MODEL_CATEGORIES, type MediaModelKind } from "../mediaModelCatalog";
import type { ModelPerformanceResult } from "../modelPerformance";
import type { useModelIntelligence } from "../hooks/useModelIntelligence";
import { ModelIntelligenceBadge } from "./ModelIntelligenceBadge";
import { ModelPerformanceIndicator } from "./ModelPerformanceIndicator";
import { ModelRankingLink } from "./ModelRankingLink";
import { SessionMediaModels, SessionMediaModelList, type SessionMediaModelProps } from "./SessionMediaModels";
import "./SessionModelDesktopPicker.css";

function ProviderIcon({ provider }: { provider: ModelProvider }) {
  const brandProps = { size: 17, color: "default" as const, "aria-hidden": true };
  switch (provider) {
    case "anthropic":
      return <SiClaude {...brandProps} />;
    case "google":
      return <SiGooglegemini {...brandProps} />;
    case "deepseek":
      return <SiDeepseek {...brandProps} />;
    case "xai":
      return <SiX {...brandProps} />;
    case "alibaba":
      return <SiQwen {...brandProps} />;
    case "meta":
      return <SiMeta {...brandProps} />;
    case "mistral":
      return <SiMistralai {...brandProps} />;
    case "moonshot":
      return <SiMoonshotai {...brandProps} />;
    case "minimax":
      return <SiMinimax {...brandProps} />;
    case "zhipu":
      return <BrainCircuit size={17} aria-hidden="true" />;
    case "other":
      return <Boxes size={17} aria-hidden="true" />;
    default:
      return <Sparkles size={17} aria-hidden="true" />;
  }
}

interface Props {
  kind: "agent" | MediaModelKind | null;
  onKind: (kind: "agent" | MediaModelKind | null) => void;
  models: string[];
  selectedModel: string;
  previewModel: string;
  query: string;
  onQuery: (query: string) => void;
  disabled: boolean;
  pending: boolean;
  loading: boolean;
  error: string | null;
  onRetry: () => void;
  onPreview: (id: string) => void;
  onSelect: (id: string) => void;
  performance: ModelPerformanceResult | null;
  intelligence: ReturnType<typeof useModelIntelligence>;
  effort: ReactNode;
  media: SessionMediaModelProps;
  onClose: () => void;
  onRestore: () => void;
  modelError: ReactNode;
  maxHeight: number | null;
}

function PrimaryPicker(props: Props) {
  return (
    <div
      className="session-model-popover model-picker-primary"
      aria-busy={props.pending}
      style={props.maxHeight === null ? undefined : { maxHeight: props.maxHeight }}
    >
      <button
        type="button"
        className="model-picker-agent"
        aria-label="Agent 模型"
        aria-expanded={props.kind === "agent"}
        aria-haspopup="dialog"
        disabled={props.disabled}
        onKeyDown={(event) => {
          if (event.key === "ArrowRight") props.onKind("agent");
        }}
        onClick={() => props.onKind("agent")}
      >
        <span>Agent</span>
        <ProviderIcon provider={modelProvider(props.selectedModel)} />
        <span className="model-picker-media-name" title={props.selectedModel}>
          {props.selectedModel}
        </span>
        <ChevronRight size={16} aria-hidden="true" />
      </button>
      <div className="model-picker-section-title">多模态模型</div>
      <SessionMediaModels
        {...props.media}
        activeKind={props.kind === "agent" ? null : props.kind}
        onKind={props.onKind}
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

function ProviderTabs({
  groups,
  category: activeCategory,
  query,
  onCategory,
}: {
  groups: ReturnType<typeof groupModelIds>;
  category: ModelPickerCategory | "all";
  query: string;
  onCategory: (value: ModelPickerCategory | "all") => void;
}) {
  return (
    <nav className="model-picker-providers" aria-label="模型分类">
      <button
        type="button"
        aria-label="全部模型"
        title="全部模型"
        aria-pressed={activeCategory === "all" && !query}
        onClick={() => {
          onCategory("all");
        }}
      >
        <LayoutGrid size={18} />
      </button>
      <button
        type="button"
        aria-label="收藏"
        title="收藏"
        aria-pressed={activeCategory === "favorites" && !query}
        onClick={() => {
          onCategory("favorites");
        }}
      >
        <Star size={18} />
      </button>
      {groups.map((group) => (
        <button
          key={group.category}
          type="button"
          aria-label={group.label}
          title={group.label}
          aria-pressed={activeCategory === group.category && !query}
          onClick={() => {
            onCategory(group.category);
          }}
        >
          <ProviderIcon provider={group.category as ModelProvider} />
        </button>
      ))}
    </nav>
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
    <div className="model-picker-list" role="listbox" aria-label="会话模型列表">
      {displayed.map((id) => (
        <div key={id} className={`model-picker-row${id === props.selectedModel ? " selected" : ""}`}>
          <div
            role="option"
            aria-label={id}
            aria-selected={id === props.selectedModel}
            aria-disabled={props.disabled}
            tabIndex={props.disabled ? -1 : 0}
            title={id}
            onMouseEnter={() => props.onPreview(id)}
            onFocus={() => props.onPreview(id)}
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
            <ProviderIcon provider={modelProvider(id)} />
            <span className="model-picker-hover-target">
              <span className="model-picker-name">{id}</span>
              <ModelIntelligenceBadge metric={props.intelligence.models?.[id]} status={props.intelligence.status} />
              <ModelPerformanceIndicator modelId={id} metric={props.performance?.models?.[id]} />
            </span>
            {id === props.selectedModel && <Check size={15} aria-hidden="true" />}
          </div>
          <button
            type="button"
            className="model-picker-favorite"
            aria-label={`${favorites.includes(id) ? "取消收藏" : "收藏"} ${id}`}
            aria-pressed={favorites.includes(id)}
            title="收藏模型"
            onClick={() => toggleFavorite(id)}
          >
            <Star size={15} fill={favorites.includes(id) ? "currentColor" : "none"} />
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
  return (
    <section
      className="session-model-popover model-picker-catalog"
      aria-label={
        props.kind === "agent"
          ? "Agent 模型选择"
          : `${MEDIA_MODEL_CATEGORIES.find((item) => item.kind === props.kind)!.label}模型选择`
      }
      style={props.maxHeight === null ? undefined : { maxHeight: props.maxHeight }}
    >
      {props.kind === "agent" && (
        <ProviderTabs
          groups={groupModelIds(props.models)}
          category={props.category}
          query={props.query}
          onCategory={props.onCategory}
        />
      )}
      <div className="model-picker-search">
        <Search size={16} aria-hidden="true" />
        <input
          aria-label="模型 ID"
          value={props.query}
          placeholder="搜索模型…"
          disabled={props.disabled}
          spellCheck={false}
          onChange={(event) => props.onQuery(event.target.value)}
        />
      </div>
      {props.kind === "agent" ? (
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
          <DesktopModelList
            {...props}
            displayed={props.displayed}
            category={props.category}
            favorites={props.favorites}
            toggleFavorite={props.toggleFavorite}
          />
          <div className="model-picker-reasoning" role="group" aria-label="模型设置">
            <div className="model-picker-section-title" title={props.previewModel}>
              思考强度 · {props.previewModel}
            </div>
            {props.effort}
          </div>
        </>
      ) : (
        <SessionMediaModelList key={props.kind} {...props.media} kind={props.kind!} query={props.query} />
      )}
      <footer>
        <ModelRankingLink />
      </footer>
    </section>
  );
}

export function SessionModelDesktopPicker(props: Props) {
  const [category, setCategory] = useState<ModelPickerCategory | "all">(() => modelProvider(props.selectedModel));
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
            setCategory(value);
            props.onQuery("");
          }}
        />
      )}
    </div>
  );
}
