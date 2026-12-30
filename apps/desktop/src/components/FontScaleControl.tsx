import { useEffect, useId, useState, useSyncExternalStore } from "react";
import { FONT_SIZE_LIMITS, getFontSize, storeFontSize, subscribeFontScale } from "../fontScale";

export function FontScaleControl() {
  const controlId = useId();
  const size = useSyncExternalStore(subscribeFontScale, getFontSize, getFontSize);
  const [draft, setDraft] = useState(String(size));
  useEffect(() => setDraft(String(size)), [size]);

  const updateSize = (value: string) => {
    setDraft(value);
  };

  const commitSize = () => {
    const value = Number(draft);
    if (draft && Number.isFinite(value) && value >= FONT_SIZE_LIMITS.min && value <= FONT_SIZE_LIMITS.max) {
      storeFontSize(value);
      setDraft(String(value));
    } else {
      setDraft(String(size));
    }
  };

  return (
    <section className="font-scale-control" aria-label="字体">
      <label className="font-size-row" htmlFor={`${controlId}-interface`}>
        <span className="font-size-copy">
          <strong>界面字号</strong>
          <small>调整聊天和设置界面的基础字号</small>
        </span>
        <span className="font-size-input">
          <input
            id={`${controlId}-interface`}
            type="number"
            min={FONT_SIZE_LIMITS.min}
            max={FONT_SIZE_LIMITS.max}
            step={0.1}
            value={draft}
            aria-label="界面字号"
            onChange={(event) => updateSize(event.target.value)}
            onBlur={commitSize}
          />
          <small>px</small>
        </span>
      </label>
    </section>
  );
}
