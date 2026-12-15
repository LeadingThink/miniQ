import { useEffect, useId, useRef, useState, type ComponentProps } from "react";
import { createPortal } from "react-dom";
import { useAnchoredPosition } from "./useAnchoredPosition";
import "./TooltipButton.css";

/** App-rendered hints also work in WebViews without native title tooltips. */
export function TooltipButton({
  title,
  children,
  "aria-describedby": describedBy,
  ...props
}: ComponentProps<"button"> & { title: string }) {
  const anchor = useRef<HTMLSpanElement>(null);
  const floating = useRef<HTMLDivElement>(null);
  const id = useId();
  const [open, setOpen] = useState(false);
  const position = useAnchoredPosition(anchor, floating, open);

  useEffect(() => {
    if (!open) return;
    const dismiss = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.stopPropagation();
      setOpen(false);
    };
    document.addEventListener("keydown", dismiss, true);
    return () => document.removeEventListener("keydown", dismiss, true);
  }, [open]);

  return (
    <span
      ref={anchor}
      className="ui-tooltip-anchor"
      onPointerEnter={(event) => {
        if (event.pointerType !== "touch") setOpen(true);
      }}
      onPointerLeave={() => setOpen(false)}
      onPointerCancel={() => setOpen(false)}
      onFocusCapture={() => setOpen(true)}
      onBlurCapture={() => setOpen(false)}
      onClickCapture={() => setOpen(false)}
    >
      <button
        type="button"
        {...props}
        aria-describedby={[describedBy, open ? id : null].filter(Boolean).join(" ") || undefined}
      >
        {children}
      </button>
      {open &&
        createPortal(
          <div
            ref={floating}
            id={id}
            role="tooltip"
            className="ui-tooltip"
            style={{
              left: position?.left ?? 0,
              top: position?.top ?? 0,
              visibility: position ? "visible" : "hidden",
            }}
          >
            {title}
          </div>,
          document.body,
        )}
    </span>
  );
}
