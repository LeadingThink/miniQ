import { ChevronRight } from "lucide-react";
import { EFFORT_LABELS, type AgentChoice, type AgentRole } from "../modelSelection";
import { modelProvider } from "../modelPickerCatalog";
import { ModelProviderIcon } from "./ModelProviderIcon";

export const AGENT_LABELS = { main: "主 Agent", subagent: "子 Agent" };

export function AgentModelRows(props: {
  choices: Record<AgentRole, AgentChoice>;
  active: AgentRole | null;
  disabled: boolean;
  onSelect: (role: AgentRole) => void;
}) {
  return (
    <div role="group" aria-label="编排模式" className="model-picker-agents">
      {(["main", "subagent"] as const).map((role) => {
        const { model, effort } = props.choices[role];
        const label = AGENT_LABELS[role];
        return (
          <button
            key={role}
            type="button"
            className="model-picker-agent"
            aria-label={label + " 模型"}
            aria-expanded={props.active === role}
            disabled={props.disabled}
            onKeyDown={(event) => {
              if (event.key === "ArrowRight") props.onSelect(role);
            }}
            onClick={() => props.onSelect(role)}
          >
            <span>{label}</span>
            <ModelProviderIcon provider={modelProvider(model)} />
            <span className="model-picker-agent-name" title={model}>{model}</span>
            <span className="model-picker-agent-effort">{effort ? EFFORT_LABELS[effort] : "默认"}</span>
            <ChevronRight size={16} aria-hidden="true" />
          </button>
        );
      })}
    </div>
  );
}
