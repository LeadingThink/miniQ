import type { CSSProperties } from "react";
import { EFFORT_LABELS, type ReasoningEffort } from "../modelSelection";
import "./ReasoningEffortSlider.css";

export function ReasoningEffortSlider({
  options,
  value,
  disabled,
  onChange,
}: {
  options: ReasoningEffort[];
  value: ReasoningEffort | null;
  disabled: boolean;
  onChange: (value: ReasoningEffort | null) => void;
}) {
  const steps = [null, ...options];
  const index = Math.max(0, steps.indexOf(value));
  return (
    <div
      className="reasoning-effort-slider"
      role="group"
      aria-label="思考强度档位"
      style={{ "--effort-intervals": options.length } as CSSProperties}
    >
      <input
        type="range"
        aria-label="思考强度"
        aria-valuetext={value ? EFFORT_LABELS[value] : "默认"}
        min={0}
        max={options.length}
        step={1}
        value={index}
        disabled={disabled}
        style={{ "--effort-progress": `${index / options.length * 100}%` } as CSSProperties}
        onChange={(event) => onChange(steps[event.currentTarget.valueAsNumber])}
      />
      <div className="reasoning-effort-ticks">
        {steps.map((effort, position) => (
          <button
            key={effort ?? "default"}
            type="button"
            aria-pressed={value === effort}
            disabled={disabled}
            style={{ left: `${position / options.length * 100}%` }}
            onClick={() => onChange(effort)}
          >
            {effort ? EFFORT_LABELS[effort] : "默认"}
          </button>
        ))}
      </div>
    </div>
  );
}
