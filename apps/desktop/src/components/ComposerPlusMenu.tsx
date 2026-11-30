import { Paperclip, Plus, Slash, Target } from "lucide-react";
import { useEffect, useId, useRef, useState } from "react";

export function ComposerPlusMenu(props: {
  canAttach: boolean;
  remoteAttachment?: boolean;
  goalMode: boolean;
  allowGoal?: boolean;
  disabled?: boolean;
  onAttach: () => void;
  onToggleGoal: () => void;
  onCommands: () => void;
}) {
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);
  const buttonRef = useRef<HTMLButtonElement>(null);
  const panelId = useId();

  useEffect(() => {
    if (!open) return;
    const closeOutside = (event: PointerEvent) => {
      if (!rootRef.current?.contains(event.target as Node)) setOpen(false);
    };
    const closeOnEscape = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      setOpen(false);
      buttonRef.current?.focus();
    };
    document.addEventListener("pointerdown", closeOutside);
    document.addEventListener("keydown", closeOnEscape);
    return () => {
      document.removeEventListener("pointerdown", closeOutside);
      document.removeEventListener("keydown", closeOnEscape);
    };
  }, [open]);

  return (
    <div className="composer-plus" ref={rootRef}>
      <button
        ref={buttonRef}
        type="button"
        className={`composer-plus-trigger${open ? " open" : ""}`}
        aria-label="更多输入方式"
        title="附件、目标与命令"
        aria-haspopup="true"
        aria-expanded={open}
        aria-controls={panelId}
        onClick={() => setOpen((value) => !value)}
      >
        <Plus size={16} aria-hidden="true" />
      </button>
      <div id={panelId} className="composer-plus-panel" role="group" aria-label="更多输入方式" hidden={!open}>
        {props.canAttach && (
          <button
            type="button"
            className="composer-plus-item"
            title={props.remoteAttachment ? "附加远程文件" : "附加文件(也可直接拖入窗口)"}
            aria-label={props.remoteAttachment ? "附加远程文件" : "附加文件"}
            disabled={props.disabled}
            onClick={() => { setOpen(false); props.onAttach(); }}
          >
            <Paperclip size={15} aria-hidden="true" />
            <span>{props.remoteAttachment ? "附加远程文件" : "附加文件"}</span>
          </button>
        )}
        {props.allowGoal && (
          <button
            type="button"
            className={`composer-plus-item composer-goal-btn${props.goalMode ? " active" : ""}`}
            aria-pressed={props.goalMode}
            onClick={() => { setOpen(false); props.onToggleGoal(); }}
            title={props.goalMode ? "取消设为目标" : "将下一条消息设为目标"}
          >
            <Target size={15} aria-hidden="true" />
            <span>目标</span>
          </button>
        )}
        <button
          type="button"
          className="composer-plus-item"
          title="命令与技能"
          disabled={props.disabled}
          onClick={() => {
            setOpen(false);
            props.onCommands();
          }}
        >
          <Slash size={15} aria-hidden="true" />
          <span>命令与技能</span>
        </button>
      </div>
    </div>
  );
}