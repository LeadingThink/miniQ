import { useContext, useEffect, useId, useLayoutEffect, useRef, useState, type KeyboardEvent } from "react";
import { createPortal } from "react-dom";
import {
  Activity,
  Download,
  FileDiff,
  Globe2,
  Laptop,
  LoaderCircle,
  MessageSquareText,
  MoreHorizontal,
  Palette,
  PanelRight,
  Search,
  Server,
  Settings,
  Share2,
  Sparkles,
  Wifi,
} from "lucide-react";
import type { MiniqAppController } from "../hooks/useMiniqApp";
import { sessionStatusLabel } from "../sessionStatus";
import { AttentionInbox } from "./AttentionInbox";
import { dispatchSessionToolbarAction } from "./TimelineToolbar";
import type { AttentionItem } from "../companionInbox";
import { OpenPreviewButton } from "./OpenPreviewButton";
import type { LocalFileTarget } from "../localFiles";
import { menuPosition } from "../menuPosition";
import { moveMenuIndex } from "../menuNavigation";
import "./AppStatus.css";
import { AppToolbar } from "./AppToolbar";
import { REMOTE_CONNECTION_DETAILS_EVENT, RemoteConnectionStatus } from "./RemoteConnectionStatus";
import { RemoteDeviceBarContext } from "../remoteDeviceBar";
import { isBillingError } from "../errorMessage";
import { BillingDialog } from "./BillingDialog";
import { GitChangesPopover } from "./GitChangesPopover";
import { SessionMenu } from "./SessionMenu";
import { useMobileLayout } from "../hooks/useMobileLayout";

export function AppStatusBar(props: {
  app: MiniqAppController;
  sideConversationOpen?: boolean;
  onToggleSideConversation?: () => void;
  onNewSideChat?: () => void;
  onOpenBrowser: () => void;
  onToggleReview: () => void;
  onOpenGit?: () => void;
  onOpenFile: (target: LocalFileTarget) => void;
  onToggleWorkbench?: () => void;
  workbenchOpen?: boolean;
  /** Shows the reminder inbox bell next to the approval inbox (only for the active app). */
  showAttentionInbox?: boolean;
  /** Portal into the single desktop top bar when this shell is active. */
  unifiedTopBar?: boolean;
  onOpenAttentionLocalItem?: (item: AttentionItem) => boolean;
}) {
  const { app } = props;
  const mobile = useMobileLayout();
  const { connected, health } = app.connection;
  const currentSession = app.catalog.currentSession;
  const currentWorkspace = app.catalog.currentWorkspace;
  const remote = app.client.mode === "remote";
  const deviceBar = useContext(RemoteDeviceBarContext);
  const canDistill = Boolean(
    currentSession &&
    !app.busy &&
    app.feed.messages.some((message) => message.role === "assistant"),
  );
  const browserLabel = remote ? "查看桌面网页记录" : "打开内置浏览器";
  const reviewFiles = app.review.data.files.length;
  const toolCalls = app.feed.toolCalls ?? [];
  const latestToolCall = toolCalls.at(-1);
  const gitRefreshKey = latestToolCall
    ? `${toolCalls.length}:${latestToolCall.id}:${latestToolCall.status}`
    : "empty";
  const connectionLabel = connected
    ? `daemon v${health?.daemonVersion ?? "?"}`
    : app.connection.phase === "connecting"
      ? app.client.sshHost
        ? "正在连接 SSH 主机"
        : "正在连接后台服务"
      : "连接中断，正在恢复";
  const title = currentSession?.title || "新对话";
  const projectName = currentWorkspace?.name;
  const sessionMenu = currentSession && (
    <SessionMenu
      session={currentSession}
      messages={app.feed.messages}
      onRename={(title) => app.actions.renameSession(currentSession.id, title)}
      onTogglePin={() => void app.actions.setSessionPinned(currentSession.id, !currentSession.pinned)}
      onNewSideChat={() => props.onNewSideChat?.()}
      onSearch={() => dispatchSessionToolbarAction(currentSession.id, "search")}
      onSummary={mobile ? () => dispatchSessionToolbarAction(currentSession.id, "summary") : undefined}
      onFork={(anchorMessageId) => app.actions.forkSession(anchorMessageId)}
      onArchive={() => void app.actions.setSessionArchived(currentSession.id, true)}
    />
  );

  const menuItems: OverflowItem[] = [
    ...(remote && deviceBar ? [
      { id: "switch-computer", label: "切换电脑", icon: <Laptop size={15} />, run: deviceBar.onSwitch },
      ...(deviceBar.onSwitchMode ? [{ id: "switch-mode", label: "切换用途", icon: <Laptop size={15} />, run: deviceBar.onSwitchMode }] : []),
      { id: "connection", label: "连接详情", icon: <Wifi size={15} />, run: () => window.dispatchEvent(new CustomEvent(REMOTE_CONNECTION_DETAILS_EVENT, { detail: app })) },
      ...(deviceBar.onAppearance ? [{ id: "appearance", label: "外观", icon: <Palette size={15} />, run: deviceBar.onAppearance }] : []),
    ] : []),
    { id: "browser", label: browserLabel, icon: <Globe2 size={15} />, disabled: remote && !currentSession, run: props.onOpenBrowser },
    ...(props.onToggleSideConversation ? [{
      id: "side-chat",
      label: props.sideConversationOpen ? "关闭侧边聊天" : "侧边聊天",
      icon: <MessageSquareText size={15} />,
      run: props.onToggleSideConversation,
    }] : []),
    ...(reviewFiles > 0 ? [{ id: "review", label: `审阅代码修改（${reviewFiles} 个文件）`, icon: <FileDiff size={15} />, run: props.onToggleReview }] : []),
    ...(currentSession ? [
      ...(!remote ? [{ id: "search-session", label: "搜索和筛选会话", icon: <Search size={15} />, shortcut: "⌘F", run: () => dispatchSessionToolbarAction(currentSession.id, "search") }] : []),
      { id: "share-session", label: "分享会话", icon: <Share2 size={15} />, run: () => dispatchSessionToolbarAction(currentSession.id, "share") },
      { id: "model-diagnostics", label: "模型调用记录", icon: <Activity size={15} />, run: () => dispatchSessionToolbarAction(currentSession.id, "diagnostics") },
      ...(!remote ? [
        { id: "export-md", label: "导出 Markdown", icon: <Download size={15} />, run: () => dispatchSessionToolbarAction(currentSession.id, "export-md") },
        { id: "export-json", label: "导出 JSON", icon: <Download size={15} />, run: () => dispatchSessionToolbarAction(currentSession.id, "export-json") },
      ] : []),
    ] : []),
    ...(canDistill ? [{ id: "distill", label: "保存为技能", icon: <Sparkles size={15} />, run: () => app.navigation.setShowDistill(true) }] : []),
    ...(app.client.sshHost && !remote ? [{ id: "ssh", label: `切换执行主机（SSH · ${app.client.sshHost}）`, icon: <Server size={15} />, run: () => app.navigation.setShowSettings(true) }] : []),
    { id: "settings", label: "设置", icon: <Settings size={15} />, shortcut: "⌘,", run: () => app.navigation.setShowSettings(true) },
  ];

  return (
    <AppToolbar sidebarCollapsed={app.navigation.sidebarCollapsed}
      unified={props.unifiedTopBar}
      onToggleSidebar={() => app.navigation.setSidebarCollapsed(!app.navigation.sidebarCollapsed)}
      title={<>
        {remote ? (
          <RemoteConnectionStatus app={app} onToggleReview={props.onToggleReview} />
        ) : (
          <>
            <span className="app-toolbar-session" title={title} data-tauri-drag-region>{title}</span>
            {projectName && (
              <span className="app-toolbar-project" title={currentWorkspace?.path ?? projectName}>
                {projectName}
              </span>
            )}
            {currentSession && currentSession.status !== "idle" && (
              <span className={`badge ${currentSession.status}`}>
                {sessionStatusLabel(currentSession.status)}
              </span>
            )}
            {!connected && (
              <span
                className={`connection-state ${app.connection.phase}`}
                title="连接恢复后会自动同步会话"
                role="status"
              >
                <LoaderCircle className="connection-spinner" size={13} />
                {connectionLabel}
              </span>
            )}
          </>
        )}
        {!mobile && sessionMenu}
      </>}
      actions={<>
        {mobile && sessionMenu}
        {props.onToggleSideConversation && (
          <button type="button" className={`statusbar-icon-button side-conversation-trigger${props.sideConversationOpen ? " active" : ""}`}
            data-tooltip="侧边聊天" title="侧边聊天" aria-label={props.sideConversationOpen ? "关闭侧边聊天" : "打开侧边聊天"}
            aria-pressed={props.sideConversationOpen ?? false} onClick={props.onToggleSideConversation}>
            <MessageSquareText size={16} />
          </button>
        )}
        {props.showAttentionInbox && (
          <AttentionInbox app={app} onOpenLocalItem={props.onOpenAttentionLocalItem} />
        )}
        {app.client.mode === "local" && currentSession && props.onOpenGit && (
          <GitChangesPopover
            client={app.client}
            sessionId={currentSession.id}
            refreshKey={gitRefreshKey}
            onOpenAll={props.onOpenGit}
          />
        )}
        {app.client.mode === "local" && (
          <OpenPreviewButton
            workspacePath={
              currentSession?.workingDirectory ??
              currentWorkspace?.path
            }
            scope={app.preview.viewScope}
            onOpen={props.onOpenFile}
            onError={app.setError}
          />
        )}
        {props.onToggleWorkbench && (
          <button
            type="button"
            className={`statusbar-icon-button${props.workbenchOpen ? " active" : ""}`}
            data-tooltip="检查器：概览、审阅、预览和浏览器"
            title="检查器：概览、审阅、预览和浏览器"
            aria-label={props.workbenchOpen ? "隐藏检查器" : "显示检查器"}
            aria-pressed={props.workbenchOpen ?? false}
            onClick={props.onToggleWorkbench}
          >
            <PanelRight size={16} />
            <span className="statusbar-action-label">检查器</span>
          </button>
        )}
        <OverflowMenu items={menuItems} status={remote ? undefined : connectionLabel} connected={connected} />
      </>}
    />
  );
}

interface OverflowItem {
  id: string;
  label: string;
  icon: React.ReactNode;
  shortcut?: string;
  disabled?: boolean;
  run: () => void;
}

function OverflowMenu({ items, status, connected }: { items: OverflowItem[]; status?: string; connected: boolean }) {
  const [open, setOpen] = useState(false);
  const [position, setPosition] = useState<{ left: number; top: number; maxHeight: number } | null>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const menu = useRef<HTMLDivElement>(null);
  const menuId = useId();

  useLayoutEffect(() => {
    if (!open) return;
    const place = () => {
      const rect = trigger.current?.getBoundingClientRect();
      if (!rect) return;
      const width = menu.current?.offsetWidth ?? 240;
      const height = menu.current?.offsetHeight ?? 200;
      const next = menuPosition(
        { left: rect.right - width, top: rect.top, bottom: rect.bottom },
        { width, height },
        { width: window.innerWidth, height: window.innerHeight },
      );
      setPosition(next);
    };
    place();
    const frame = window.requestAnimationFrame(() => {
      place();
      menu.current?.querySelector<HTMLButtonElement>("button:not(:disabled)")?.focus();
    });
    window.addEventListener("resize", place);
    return () => {
      window.cancelAnimationFrame(frame);
      window.removeEventListener("resize", place);
    };
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const outside = (event: MouseEvent) => {
      const target = event.target as Node;
      if (menu.current?.contains(target) || trigger.current?.contains(target)) return;
      setOpen(false);
    };
    document.addEventListener("mousedown", outside);
    return () => document.removeEventListener("mousedown", outside);
  }, [open]);

  const close = (refocus = true) => {
    setOpen(false);
    if (refocus) trigger.current?.focus();
  };

  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const buttons = Array.from(menu.current?.querySelectorAll<HTMLButtonElement>("button:not(:disabled)") ?? []);
    const current = buttons.indexOf(document.activeElement as HTMLButtonElement);
    let next: number;
    if (event.key === "ArrowDown") next = moveMenuIndex(current, buttons.length, 1);
    else if (event.key === "ArrowUp") next = moveMenuIndex(current, buttons.length, -1);
    else if (event.key === "Home") next = 0;
    else if (event.key === "End") next = buttons.length - 1;
    else if (event.key === "Escape" || event.key === "Tab") {
      if (event.key === "Escape") event.preventDefault();
      close(event.key === "Escape");
      return;
    } else return;
    event.preventDefault();
    buttons[next]?.focus();
  };

  return (
    <>
      <button
        ref={trigger}
        type="button"
        className={`statusbar-icon-button${open ? " active" : ""}`}
        data-tooltip="更多操作"
        title="更多操作"
        aria-label="更多操作"
        aria-haspopup="menu"
        aria-expanded={open}
        aria-controls={open ? menuId : undefined}
        onClick={() => setOpen((value) => !value)}
      >
        <MoreHorizontal size={16} />
      </button>
      {open && createPortal(
        <div
          ref={menu}
          id={menuId}
          className="dropdown-menu app-toolbar-menu"
          role="menu"
          aria-label="更多操作"
          onKeyDown={onKeyDown}
          style={{
            position: "fixed",
            left: position?.left ?? 0,
            top: position?.top ?? 0,
            maxHeight: position?.maxHeight,
            visibility: position ? "visible" : "hidden",
          }}
        >
          {items.map((item) => (
            <button
              key={item.id}
              type="button"
              role="menuitem"
              className="dropdown-item app-toolbar-menu-item"
              disabled={item.disabled}
              onClick={() => {
                item.run();
                close(false);
              }}
            >
              <span className="app-toolbar-menu-icon" aria-hidden="true">{item.icon}</span>
              <span className="app-toolbar-menu-label">{item.label}</span>
              {item.shortcut && <kbd className="app-toolbar-menu-shortcut" aria-hidden="true">{item.shortcut}</kbd>}
            </button>
          ))}
          {status && (
            <div className="app-toolbar-menu-status" role="presentation">
              <span className={`dot ${connected ? "ok" : ""}`} aria-hidden="true" />
              {status}
            </div>
          )}
        </div>,
        document.body,
      )}
    </>
  );
}

export function AppErrorBanner({ app }: { app: MiniqAppController }) {
  const deviceBar = useContext(RemoteDeviceBarContext);
  if (!app.error) return null;
  const billing = isBillingError(app.error);
  const disconnected = app.client.mode === "remote" && !app.connection.connected;
  return (
    <>
    {billing && <BillingDialog error={app.error} onChangeKey={() => app.navigation.openSettings("services")} />}
    <div className="error-banner" role="alert">
      <span style={{ flex: 1 }}>{app.error}
        {disconnected && deviceBar && !billing && <span style={{ display: "block" }}>可点击顶部电脑名称旁的下拉箭头，手动切换电脑。</span>}
      </span>
      {billing && <button type="button" className="ghost" onClick={() => app.navigation.openSettings("services")}>更换 API Key</button>}
      {disconnected && <button type="button" className="ghost" onClick={() => app.navigation.setShowSettings(true)}>连接设置</button>}
      <button
        type="button"
        className="banner-close"
        aria-label="关闭错误提示"
        onClick={app.dismissError}
      >
        ✕
      </button>
    </div>
    </>
  );
}
