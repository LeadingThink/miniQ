import type { ModelIntelligence } from "../modelIntelligence";
import "./ModelIntelligenceBadge.css";

export function ModelIntelligenceBadge({ metric, status }: { metric?: ModelIntelligence; status: "loading" | "ready" | "error" }) {
  const major = metric?.version?.match(/^v(\d+)(?:\.|$)/)?.[1];
  const version = metric?.version ? `AA ${major ? `v${major}` : metric.version}` : null;
  const label = metric ? `智能分 ${metric.score}${version ? ` · ${version}` : ""}`
    : status === "loading" ? "智能分 加载中" : status === "error" ? "智能分 暂不可用" : "智能分 暂无";
  const title = metric ? [metric.description, metric.version && `AA ${metric.version}`].filter(Boolean).join(" · ") || label : label;
  return <span className="model-intelligence-badge" title={title}>{label}</span>;
}