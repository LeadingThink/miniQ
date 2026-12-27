import { RefreshCw, Search, X } from "lucide-react";
import { type ReactNode, type RefObject } from "react";
import type { ModelPerformanceResult } from "../modelPerformance";
import type { useModelIntelligence } from "../hooks/useModelIntelligence";
import { ModelIntelligenceBadge } from "./ModelIntelligenceBadge";
import { ModelPerformanceIndicator } from "./ModelPerformanceIndicator";
import { ModelRankingLink } from "./ModelRankingLink";

import { AGENT_LABELS } from "./AgentModelRows";
import type { AgentRole } from "../modelSelection";

interface Props {
  ref?: RefObject<HTMLDivElement | null>;
  models: string[];
  selectedModel: string;
  agentRows: ReactNode;
  action: ReactNode;
  role: AgentRole;
  expandedModel: string;
  query: string;
  disabled: boolean;
  pending: boolean;
  loading: boolean;
  error: string | null;
  intelligence: ReturnType<typeof useModelIntelligence>;
  performance: ModelPerformanceResult | null;
  effort: ReactNode;
  media: ReactNode;
  modelError: ReactNode;
  onClose: () => void;
  onCollapse: () => void;
  onQuery: (query: string) => void;
  onSelect: (id: string) => void;
  onRetry: () => void;
  onRestore: () => void;
}

function MobileModelRow({ id, ...props }: Props & { id: string }) {
  const selected = id === props.selectedModel;
  return (
    <div className={`model-picker-row${selected ? " selected" : ""}${id === props.expandedModel ? " active" : ""}`}>
      <div
        tabIndex={props.disabled ? -1 : 0}
        role="option"
        aria-label={id}
        aria-selected={selected}
        aria-disabled={props.disabled}
        title={id}
        onKeyDown={(event) => {
          if (!props.disabled && event.target === event.currentTarget && (event.key === "Enter" || event.key === " ")) {
            event.preventDefault();
            props.onSelect(id);
          }
        }}
        onClick={() => {
          if (!props.disabled) props.onSelect(id);
        }}
      >
        <span className="model-picker-hover-target">
          <span className="model-picker-name">{id}</span>
          <ModelIntelligenceBadge metric={props.intelligence.models?.[id]} status={props.intelligence.status} />
          <ModelPerformanceIndicator modelId={id} metric={props.performance?.models?.[id]} />
        </span>
      </div>
      {props.expandedModel === id && (
        <div className="model-picker-inline-effort" aria-label="思考强度">
          <span className="model-picker-effort-title">思考强度</span>
          {props.effort}
          {props.role === "main" && (
            <>
              <span className="model-picker-effort-title">多模态模型</span>
              {props.media}
            </>
          )}
        </div>
      )}
    </div>
  );
}

export function SessionModelMobilePicker(props: Props) {
  return (
    <div
      ref={props.ref}
      className="session-model-popover"
      aria-busy={props.pending}
      onKeyDown={(event) => {
        if (event.key === "Escape") {
          event.preventDefault();
          event.stopPropagation();
          if (props.expandedModel) props.onCollapse();
          else props.onClose();
        }
      }}
    >
      <header>
        <strong>选择模型</strong>
        <button type="button" className="icon-button" aria-label="关闭模型选择" onClick={props.onClose}>
          <X size={15} />
        </button>
      </header>
      {props.agentRows}
      <div className="model-picker-search">
        <Search size={14} aria-hidden="true" />
        <input
          value={props.query}
          placeholder="搜索模型"
          aria-label="模型 ID"
          disabled={props.disabled}
          spellCheck={false}
          onChange={(event) => props.onQuery(event.target.value)}
        />
      </div>
      {props.loading && (
        <span role="status" className="model-picker-status">
          正在读取模型列表
        </span>
      )}
      {props.error && (
        <div role="alert" className="model-picker-status">
          {props.error}
          <button className="icon-button" type="button" aria-label="重试模型列表" onClick={props.onRetry}>
            <RefreshCw size={14} />
          </button>
        </div>
      )}
      <div className="model-picker-list" role="listbox" aria-label={AGENT_LABELS[props.role] + " 模型列表"}>
        {props.models.map((id) => (
          <MobileModelRow key={id} {...props} id={id} />
        ))}
        {!props.models.length && !props.loading && <span className="model-picker-status">没有匹配的文本模型</span>}
      </div>
      {props.modelError}
      <footer>
        <button type="button" className="ghost" disabled={props.disabled} onClick={props.onRestore}>
          <RefreshCw size={14} />
          恢复默认
        </button>
        <ModelRankingLink />
        {props.action}
      </footer>
    </div>
  );
}
