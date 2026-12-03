import type { ModelIntelligence } from "../modelIntelligence";
import { normalizeIntelligenceDescription } from "../modelIntelligence";
import { useState } from "react";
import { openExternalUrl } from "../externalLinks";
import "./ModelIntelligenceBadge.css";

export function ModelIntelligenceBadge({ metric, status }: { metric?: ModelIntelligence; status: "loading" | "ready" | "error" }) {
  const [failed, setFailed] = useState(false);
  const major = metric?.version?.match(/^v(\d+)(?:\.|$)/)?.[1];
  const version = metric?.version ? `AA ${major ? `v${major}` : metric.version}` : null;
  const label = metric ? `智能分 ${metric.score}${version ? ` · ${version}` : ""}`
    : status === "loading" ? "智能分 加载中" : status === "error" ? "智能分 暂不可用" : "智能分 暂无";
  const href = metric?.indexId && /^[a-zA-Z0-9][a-zA-Z0-9_-]*$/.test(metric.indexId)
    ? `https://artificialanalysis.ai/zh/models/${encodeURIComponent(metric.indexId)}` : null;
  const updated = typeof metric?.updatedAt === "number" && metric.updatedAt > 0 ? new Date(metric.updatedAt * 1000) : null;
  const updatedDate = updated && Number.isFinite(updated.getTime()) ? updated.toISOString().split("T")[0] : null;
  const title = metric ? [metric.description && normalizeIntelligenceDescription(metric.description), metric.version && `AA Intelligence Index ${metric.version}`,
    updatedDate && `更新于 ${updatedDate}`, `分数以官网为准${href ? "，点击查看模型页" : ""}`].filter(Boolean).join(" · ") : label;
  if (!href) return <span className="model-intelligence-badge" title={title}>{label}</span>;
  return <a className="model-intelligence-badge" href={href} target="_blank" rel="noopener noreferrer"
    title={failed ? `${title} · 无法打开评分详情，请重试` : title}
    onKeyDown={(event) => event.stopPropagation()}
    onClick={(event) => {
      event.preventDefault();
      event.stopPropagation();
      setFailed(false);
      void openExternalUrl(href).catch(() => setFailed(true));
    }}>{label}{failed && <span role="alert">（打开失败）</span>}</a>;
}