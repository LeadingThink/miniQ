import type { ReactNode } from "react";
import { createPortal } from "react-dom";
import { PanelLeftClose, PanelLeftOpen } from "lucide-react";
import { useMobileLayout } from "../hooks/useMobileLayout";
import { useUnifiedTopBarHost } from "../unifiedTopBar";
import "./AppStatus.css";

/** The same conversation header for local and API-backed sessions. */
export function AppToolbar(props: {
  sidebarCollapsed: boolean;
  onToggleSidebar: () => void;
  title: ReactNode;
  actions: ReactNode;
  /** Portal into the unified desktop top bar when this shell is active. */
  unified?: boolean;
}) {
  const mobile = useMobileLayout();
  const topBarHost = useUnifiedTopBarHost();
  const inMenubar = Boolean(props.unified && !mobile && topBarHost);
  const label = `${props.sidebarCollapsed ? "显示" : "隐藏"}侧栏`;
  const toolbar = <div className={`statusbar app-toolbar${inMenubar ? " in-menubar" : ""}`} data-tauri-drag-region>
    <button type="button" className="statusbar-icon-button app-toolbar-sidebar"
      data-tooltip={`${label}（⌘/Ctrl+B）`} title={`${label}（⌘/Ctrl+B）`} aria-label={label}
      onClick={props.onToggleSidebar}>
      {props.sidebarCollapsed ? <PanelLeftOpen size={16} /> : <PanelLeftClose size={16} />}
    </button>
    <div className="app-toolbar-title" data-tauri-drag-region>{props.title}</div>
    <div className="app-toolbar-actions">{props.actions}</div>
  </div>;
  return inMenubar && topBarHost ? createPortal(toolbar, topBarHost) : toolbar;
}
