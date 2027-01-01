import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { errorMessage } from "../errorMessage";
import { RpcClient } from "../rpc";
import { isTauriRuntime } from "../runtime";
import { isMobileLayout } from "../mobileViewport";
import { useDesktopHost } from "../desktopHost";
import { hostKey } from "../hostWorkspace";
import { loadUnread, saveUnread, withUnread } from "../unreadStore";
import type { SettingsTab } from "../settingsNavigation";
import type {
  ApprovalMode,
  MessageAttachment,
  PastedTextContent,
  QueuedMessage,
  Session,
  SessionStatus,
  Workspace,
} from "../types";
import { useDaemonConnection } from "./useDaemonConnection";
import { useAppUpdater } from "./useAppUpdater";
import { useFilePreview } from "./useFilePreview";
import { useCompanionNavigation } from "./useCompanionNavigation";
import { useSessionLifecycleActions } from "./useSessionLifecycleActions";
import { useProcessLoader } from "./useProcessLoader";
import { useSessionFeed } from "./useSessionFeed";
import { useSessionModel } from "./useSessionModel";
import { useSessionDiff } from "./useSessionDiff";
import { useSessionError } from "./useSessionError";
import { useToast } from "../components/ui/Toast";
import { isSessionRunning, isSessionTerminal } from "../sessionStatus";
import { BROWSER_DRAFT_CREATED_EVENT, type BrowserDraftCreatedDetail } from "../browserTabs";

export type AppPage = "schedule" | "skills" | "mcp" | "plugins" | null;

async function pickDirectory(): Promise<string | null> {
  if (isTauriRuntime()) {
    const { open } = await import("@tauri-apps/plugin-dialog");
    const selected = await open({
      directory: true,
      multiple: false,
      title: "选择工作区文件夹",
    });
    return typeof selected === "string" ? selected : null;
  }
  return window.prompt("工作区目录(绝对路径):");
}

function useRpcClient(): RpcClient {
  const desktop = useDesktopHost();
  const clientRef = useRef<RpcClient>(undefined);
  const lifecycle = useRef(0);
  if (!clientRef.current) clientRef.current = desktop ? desktop.clientFor(desktop.host) : new RpcClient();
  useEffect(() => {
    if (desktop) return;
    const generation = ++lifecycle.current;
    return () => {
      // Let connection/event hooks unsubscribe first. StrictMode's immediate
      // remount keeps its client; a real host switch disposes only the old one.
      queueMicrotask(() => {
        if (generation === lifecycle.current) clientRef.current?.disconnect("workspace detached");
      });
    };
  }, []);
  return clientRef.current;
}

function useCatalog(client: RpcClient) {
  const desktop = useDesktopHost();
  const cached = desktop?.catalogs[hostKey(client.sshHost)];
  const [localWorkspaces, setWorkspaces] = useState<Workspace[]>([]);
  const workspaces = cached?.workspaces ?? localWorkspaces;
  type SessionRow = Omit<Session, "workingDirectory"> & { workingDirectory?: string };
  const [localSessions, setSessions] = useState<SessionRow[]>([]);
  const sessionRows = cached?.sessions ?? localSessions;
  // The mobile website is updated before every connected desktop has migrated.
  const sessions = useMemo<Session[]>(() => sessionRows.map((session) => ({
    ...session,
    workingDirectory: session.workingDirectory ?? workspaces.find((workspace) => workspace.id === session.workspaceId)?.path ?? "",
  })), [sessionRows, workspaces]);
  const [selectedWorkspaceId, setSelectedWorkspaceId] = useState<string | null>(() => desktop?.destination.workspaceId ?? null);
  const [blankDraft, setBlankDraft] = useState(false);
  const [currentSessionId, setCurrentSessionState] = useState<string | null>(null);
  const navigationEpoch = useRef(0);
  const sessionRefresh = useRef<Promise<void> | null>(null);
  const sessionRefreshQueued = useRef(false);
  const setCurrentSessionId = useCallback((sessionId: string | null) => {
    navigationEpoch.current++;
    setCurrentSessionState(sessionId);
  }, []);

  const refreshSessions = useCallback(() => {
    if (desktop) return desktop.refreshCatalog(client.sshHost);
    sessionRefreshQueued.current = true;
    if (sessionRefresh.current) return sessionRefresh.current;
    sessionRefresh.current = (async () => {
      do {
        sessionRefreshQueued.current = false;
        const result = await client.call<{ sessions: SessionRow[] }>("session.list", {});
        setSessions(result.sessions);
      } while (sessionRefreshQueued.current);
    })().finally(() => { sessionRefresh.current = null; });
    return sessionRefresh.current;
  }, [client, desktop?.refreshCatalog]);

  const refreshWorkspaces = useCallback(async () => {
    if (desktop) { await desktop.refreshCatalog(client.sshHost); return; }
    type WorkspaceRow = Omit<Workspace, "additionalPaths"> & { additionalPaths?: string[] };
    const result = await client.call<{ workspaces: WorkspaceRow[] }>("workspace.list");
    setWorkspaces(result.workspaces.map((workspace) => ({ ...workspace, additionalPaths: workspace.additionalPaths ?? [] })));
  }, [client, desktop?.refreshCatalog]);

  const updateSessionStatus = useCallback(
    (sessionId: string, status: SessionStatus) => {
      setSessions((current) =>
        current.map((session) =>
          session.id === sessionId ? { ...session, status } : session,
        ),
      );
    },
    [],
  );

  const currentSession = useMemo(
    () => sessions.find((session) => session.id === currentSessionId) ?? null,
    [sessions, currentSessionId],
  );
  const selectedWorkspace = useMemo(
    () =>
      blankDraft
        ? null
        : workspaces.find((workspace) => workspace.id === selectedWorkspaceId) ??
          workspaces[0] ??
          null,
    [blankDraft, workspaces, selectedWorkspaceId],
  );
  const currentWorkspace = useMemo(
    () =>
      currentSession
        ? workspaces.find((workspace) => workspace.id === currentSession.workspaceId) ?? null
        : selectedWorkspace,
    [workspaces, currentSession, selectedWorkspace],
  );
  const workspacePathsJson = JSON.stringify(
    currentWorkspace
      ? [currentWorkspace.path, ...currentWorkspace.additionalPaths].filter(Boolean)
      : [],
  );
  const currentWorkspacePaths = useMemo(() => JSON.parse(workspacePathsJson) as string[], [workspacePathsJson]);

  return {
    workspaces,
    sessions,
    selectedWorkspaceId,
    currentSessionId,
    navigationEpoch,
    currentSession,
    selectedWorkspace,
    currentWorkspace,
    currentWorkspacePaths,
    setSelectedWorkspaceId,
    setBlankDraft,
    setCurrentSessionId,
    refreshSessions,
    refreshWorkspaces,
    updateSessionStatus,
  };
}

function useNavigationState() {
  const desktop = useDesktopHost();
  const [showRemoteFolder, setShowRemoteFolder] = useState(false);
  const [editingWorkspaceId, setEditingWorkspaceId] = useState<string | null>(null);
  const [showExternalImport, setShowExternalImport] = useState(false);
  const [showSettings, setShowSettingsState] = useState(false);
  const [settingsTab, setSettingsTab] = useState<SettingsTab | undefined>();
  const setShowSettings = useCallback((open: boolean) => {
    setShowSettingsState(open);
    if (!open) setSettingsTab(undefined);
  }, []);
  /** Open the settings sheet, optionally on a specific group (技能 / MCP 连接 / 插件 ...). */
  const openSettings = useCallback((tab?: SettingsTab) => {
    setSettingsTab(tab);
    setShowSettingsState(true);
  }, []);
  const [showDistill, setShowDistill] = useState(false);
  const [showSearch, setShowSearch] = useState(false);
  const [sidebarCollapsed, setSidebarCollapsed] = useState(isMobileLayout);
  const [page, setPage] = useState<AppPage>(null);
  return {
    showRemoteFolder,
    setShowRemoteFolder,
    editingWorkspaceId,
    setEditingWorkspaceId,
    showExternalImport,
    showSettings,
    settingsTab,
    openSettings,
    showDistill,
    showSearch,
    sidebarCollapsed: desktop?.sidebarCollapsed ?? sidebarCollapsed,
    page,
    setShowExternalImport,
    setShowSettings,
    setShowDistill,
    setShowSearch,
    setSidebarCollapsed: desktop?.setSidebarCollapsed ?? setSidebarCollapsed,
    setPage,
  };
}

export type Catalog = ReturnType<typeof useCatalog>;
export type NavigationState = ReturnType<typeof useNavigationState>;
export type SessionFeed = ReturnType<typeof useSessionFeed>;
type ErrorSetter = (message: string | null) => void;

async function cancelSessionTurn(client: RpcClient, sessionId: string | null): Promise<void> {
  if (!sessionId) return;
  await client.call("session.cancel", { sessionId });
}

async function cancelSessionTurnAndWait(client: RpcClient, sessionId: string | null): Promise<void> {
  await cancelSessionTurn(client, sessionId);
  if (!sessionId) return;
  for (let attempt = 0; attempt < 50; attempt += 1) {
    const result = await client.call<{ sessions: Array<{ id: string; status: SessionStatus }> }>("session.list", {});
    const session = result.sessions.find((item) => item.id === sessionId);
    if (!session || isSessionTerminal(session.status)) return;
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  throw new Error("任务仍在停止，请稍后再更新。");
}

function useNavigationActions(
  catalog: Catalog,
  navigation: NavigationState,
  feed: SessionFeed,
  resetApprovalMode: () => void,
) {
  const { setCurrentSessionId, setSelectedWorkspaceId, setBlankDraft } = catalog;
  const { setShowSettings, setShowSearch, setPage } = navigation;
  const { reset } = feed;

  const newChat = useCallback(() => {
    resetApprovalMode();
    setBlankDraft(true);
    setCurrentSessionId(null);
    reset(null);
    window.dispatchEvent(new Event("miniq:new-chat"));
    setShowSettings(false);
    setShowSearch(false);
    setPage(null);
  }, [reset, resetApprovalMode, setBlankDraft, setCurrentSessionId, setPage, setShowSearch, setShowSettings]);

  const selectWorkspace = useCallback(
    (workspaceId: string) => {
      resetApprovalMode();
      setBlankDraft(false);
      setSelectedWorkspaceId(workspaceId);
      setCurrentSessionId(null);
      setPage(null);
      reset(null);
    },
    [reset, resetApprovalMode, setBlankDraft, setCurrentSessionId, setPage, setSelectedWorkspaceId],
  );

  const selectProject = useCallback(
    (workspaceId: string | null) => {
      resetApprovalMode();
      if (!workspaceId) {
        setBlankDraft(true);
        setSelectedWorkspaceId(null);
      } else {
        setBlankDraft(false);
        setSelectedWorkspaceId(workspaceId);
      }
      setCurrentSessionId(null);
      reset(null);
    },
    [reset, resetApprovalMode, setBlankDraft, setCurrentSessionId, setSelectedWorkspaceId],
  );

  return { newChat, selectWorkspace, selectProject };
}

function useWorkspaceActions(
  client: RpcClient,
  catalog: Catalog,
  setError: ErrorSetter,
  openRemoteFolder: () => void,
) {
  const desktop = useDesktopHost();
  const canManage = (desktop?.root ?? client).mode === "local";
  const {
    refreshWorkspaces,
    setSelectedWorkspaceId,
    setBlankDraft,
    setCurrentSessionId,
  } = catalog;

  const openWorkspace = useCallback(async () => {
    if (!canManage) { setError("请在桌面端添加或授权工作区目录"); return; }
    if (client.sshHost) { openRemoteFolder(); return; }
    const path = await pickDirectory();
    if (!path) return;
    try {
      const workspace = await client.call<Workspace>("workspace.open", { path });
      await refreshWorkspaces();
      setBlankDraft(false);
      setSelectedWorkspaceId(workspace.id);
      setCurrentSessionId(null);
      setError(null);
    } catch (error) {
      setError(errorMessage(error));
    }
  }, [client, canManage, refreshWorkspaces, setBlankDraft, setCurrentSessionId, setError, setSelectedWorkspaceId, openRemoteFolder]);

  const openRemoteWorkspace = useCallback(async (path: string) => {
    if (!canManage) throw new Error("请在桌面端添加或授权工作区目录");
    const workspace = await client.call<Workspace>("workspace.open", { path });
    await refreshWorkspaces();
    setBlankDraft(false);
    setSelectedWorkspaceId(workspace.id);
    setCurrentSessionId(null);
    setError(null);
  }, [client, canManage, refreshWorkspaces, setBlankDraft, setCurrentSessionId, setError, setSelectedWorkspaceId]);

  const createBlankProject = useCallback(
    async (name: string) => {
      try {
        const workspace = await client.call<Workspace>("workspace.create", { name });
        await refreshWorkspaces();
        setBlankDraft(false);
        setSelectedWorkspaceId(workspace.id);
        setCurrentSessionId(null);
        setError(null);
      } catch (error) {
        setError(errorMessage(error));
      }
    },
    [client, refreshWorkspaces, setBlankDraft, setCurrentSessionId, setError, setSelectedWorkspaceId],
  );

  const deleteWorkspace = useCallback(
    async (workspaceId: string) => {
      try {
        await client.call("workspace.delete", { workspaceId });
        await refreshWorkspaces();
        if (catalog.selectedWorkspaceId === workspaceId) {
          setSelectedWorkspaceId(null);
          setCurrentSessionId(null);
        }
      } catch (err) {
        console.error("Failed to delete workspace:", err);
        setError(err instanceof Error ? err.message : "删除项目失败");
      }
    },
    [client, catalog.selectedWorkspaceId, refreshWorkspaces, setCurrentSessionId, setError, setSelectedWorkspaceId],
  );

  const renameWorkspace = useCallback(
    async (workspaceId: string, name: string) => {
      try {
        await client.call("workspace.rename", { workspaceId, name });
        await refreshWorkspaces();
      } catch (err) {
        console.error("Failed to rename workspace:", err);
        setError(err instanceof Error ? err.message : "重命名项目失败");
      }
    },
    [client, refreshWorkspaces, setError],
  );

  return { openWorkspace, openRemoteWorkspace, createBlankProject, deleteWorkspace, renameWorkspace };
}

type SessionLifecycle = ReturnType<typeof useSessionLifecycleActions>;

function useTurnActions(
  client: RpcClient,
  catalog: Catalog,
  lifecycle: SessionLifecycle,
  setError: ErrorSetter,
  sessionModel: ReturnType<typeof useSessionModel>,
  ensureProviderConfigured: () => Promise<boolean>,
  approvalMode: ApprovalMode,
) {
  const { openSession } = lifecycle;

  const sendMessage = useCallback(
    async (content: string, attachments: string[] = [], asGoal = false, pastedText?: PastedTextContent) => {
      if (!catalog.currentSessionId) return false;
      if (!await ensureProviderConfigured()) return false;
      setError(null);
      try {
        if (asGoal) {
          await client.call("session.goal.update", {
            sessionId: catalog.currentSessionId,
            goal: content,
            status: "active",
            tokenBudget: null,
          });
        }
        await client.call("session.sendMessage", {
          sessionId: catalog.currentSessionId,
          message: { role: "user", content, attachments, pastedText },
        });
        void catalog.refreshSessions();
        return true;
      } catch (error) {
        setError(errorMessage(error));
        return false;
      }
    },
    [catalog.currentSessionId, catalog.refreshSessions, client, ensureProviderConfigured, setError],
  );

  const rewriteMessage = useCallback(
    async (messageId: string, content: string, attachments: string[] = [], asGoal = false) => {
      if (!catalog.currentSessionId) return false;
      if (!await ensureProviderConfigured()) return false;
      setError(null);
      try {
        if (asGoal) {
          await client.call("session.goal.update", {
            sessionId: catalog.currentSessionId,
            goal: content,
            status: "active",
            tokenBudget: null,
          });
        }
        await client.call("session.rewriteMessage", {
          sessionId: catalog.currentSessionId,
          messageId,
          message: { role: "user", content, attachments },
        });
        void catalog.refreshSessions();
        return true;
      } catch (error) {
        setError(errorMessage(error));
        return false;
      }
    },
    [catalog.currentSessionId, catalog.refreshSessions, client, ensureProviderConfigured, setError],
  );

  const startTask = useCallback(
    async (content: string, attachments: string[] = [], asGoal = false, pastedText?: PastedTextContent) => {
      if (!await ensureProviderConfigured()) return false;
      if (!sessionModel.ready || sessionModel.pending) return false;
      setError(null);
      try {
        const epoch = catalog.navigationEpoch.current;
        const workspaceId = catalog.selectedWorkspace?.id;
        const session = await client.call<Session>("session.create", {
          ...(workspaceId ? { workspaceId } : {}),
          approvalMode,
          modelSettings: sessionModel.settings,
        });
        if (epoch === catalog.navigationEpoch.current) {
          window.dispatchEvent(new CustomEvent<BrowserDraftCreatedDetail>(BROWSER_DRAFT_CREATED_EVENT, {
            detail: { hostId: client.sshHost, workspaceId: workspaceId ?? "", sessionId: session.id },
          }));
        }
        if (asGoal) {
          await client.call("session.goal.update", {
            sessionId: session.id,
            goal: content,
            status: "active",
            tokenBudget: null,
          });
        }
        await client.call("session.sendMessage", {
          sessionId: session.id,
          message: { role: "user", content, attachments, pastedText },
        });
        if (epoch === catalog.navigationEpoch.current) await openSession(session.id);
        void catalog.refreshSessions();
        return true;
      } catch (error) {
        setError(errorMessage(error));
        return false;
      }
    },
    [
      catalog.refreshSessions,
      catalog.selectedWorkspace,
      client,
      catalog.navigationEpoch,
      ensureProviderConfigured,
      openSession,
      setError,
      sessionModel,
      approvalMode,
    ],
  );

  const cancelTurn = useCallback(async () => {
    await cancelSessionTurn(client, catalog.currentSessionId);
  }, [catalog.currentSessionId, client]);

  const pauseTurn = useCallback(async () => {
    if (!catalog.currentSessionId) return;
    await client.call("session.pause", { sessionId: catalog.currentSessionId });
  }, [catalog.currentSessionId, client]);

  const resumeTurn = useCallback(async () => {
    if (!catalog.currentSessionId) return;
    await client.call("session.resume", { sessionId: catalog.currentSessionId });
  }, [catalog.currentSessionId, client]);

  /** Remove a message from the pending queue. */
  const removeQueued = useCallback(
    async (queuedMessageId: string) => {
      await client.call("session.queueRemove", { queuedMessageId });
    },
    [client],
  );

  /** "调整方向": promote a queued message and interrupt the running turn. */
  const steerQueued = useCallback(
    async (queuedMessageId: string) => {
      await client.call("session.queueSteer", { queuedMessageId });
    },
    [client],
  );

  const updateQueued = useCallback(
    async (original: QueuedMessage, content: string, attachments: MessageAttachment[]) => {
      await client.call("session.queueUpdate", {
        sessionId: original.sessionId,
        queuedMessageId: original.id,
        expectedContent: original.content,
        expectedAttachments: original.attachments ?? [],
        content,
        attachments,
      });
    },
    [client],
  );

  const moveQueued = useCallback(
    async (item: QueuedMessage, direction: "up" | "down") => {
      await client.call("session.queueMove", {
        sessionId: item.sessionId,
        queuedMessageId: item.id,
        expectedPosition: item.position,
        direction,
      });
    },
    [client],
  );

  return { sendMessage, rewriteMessage, startTask, pauseTurn, resumeTurn, cancelTurn, removeQueued, steerQueued, updateQueued, moveQueued };
}

function useInteractionActions(
  client: RpcClient,
  setError: ErrorSetter,
  filesRestored: () => void,
) {
  const toast = useToast();
  const resolveApproval = useCallback(
    async (approvalId: string, decision: string) => {
      try {
        await client.call("approval.resolve", { approvalId, decision });
      } catch (error) {
        setError(errorMessage(error));
      }
    },
    [client, setError],
  );

  const resolveQuestion = useCallback(
    (questionId: string, answer: string) =>
      client.call<void>("question.resolve", { questionId, answer }),
    [client],
  );

  const rollbackCheckpoint = useCallback(
    async (checkpointId: string) => {
      try {
        const result = await client.call<{ restored: string }>("checkpoint.rollback", {
          checkpointId,
        });
        filesRestored();
        setError(null);
        toast.show({ tone: "success", message: `已恢复: ${result.restored}` });
      } catch (error) {
        setError(errorMessage(error));
      }
    },
    [client, filesRestored, setError, toast],
  );

  return { resolveApproval, resolveQuestion, rollbackCheckpoint };
}

export function useMiniqApp(active = true) {
  const desktop = useDesktopHost();
  const client = useRpcClient();
  const [connectionError, setConnectionError] = useState<string | null>(null);
  const [unreadSessionIds, setUnreadSessionIds] = useState<Set<string>>(() => (desktop ? new Set() : loadUnread(hostKey(client.sshHost))));
  const persistedUnread = useRef(unreadSessionIds);
  useEffect(() => {
    // With a desktop host, the shared host catalogs own persistence.
    if (desktop || persistedUnread.current === unreadSessionIds) return;
    persistedUnread.current = unreadSessionIds;
    saveUnread(hostKey(client.sshHost), unreadSessionIds);
  }, [desktop, client, unreadSessionIds]);
  const catalog = useCatalog(client);
  const [sessionError, setError, setSessionError] = useSessionError(
    catalog.currentSessionId ?? `draft:${catalog.selectedWorkspace?.id ?? ""}`,
  );
  const sessionModel = useSessionModel(
    client,
    catalog.currentSessionId,
    catalog.selectedWorkspace?.id ?? null,
  );
  const markSessionSeen = useCallback((sessionId: string) => {
    desktop?.markSeen(client.sshHost, sessionId);
    setUnreadSessionIds((current) => {
      if (!current.has(sessionId)) return current;
      const next = new Set(current);
      next.delete(sessionId);
      return next;
    });
  }, [desktop?.markSeen, client]);
  const markSessionUnread = useCallback((sessionId: string) => {
    desktop?.setUnread(client.sshHost, sessionId, true);
    setUnreadSessionIds((current) => withUnread(current, sessionId, true) ?? current);
  }, [desktop?.setUnread, client]);
  const markAllSessionsRead = useCallback(() => {
    desktop?.markAllSeen();
    setUnreadSessionIds((current) => (current.size ? new Set() : current));
  }, [desktop?.markAllSeen]);
  const handleSessionStatusChanged = useCallback(
    (sessionId: string, status: SessionStatus) => {
      const previous = catalog.sessions.find((session) => session.id === sessionId)?.status;
      catalog.updateSessionStatus(sessionId, status);
      if (
        catalog.currentSessionId !== sessionId &&
        previous &&
        isSessionRunning(previous) &&
        isSessionTerminal(status)
      ) {
        setUnreadSessionIds((current) => {
          if (current.has(sessionId)) return current;
          const next = new Set(current);
          next.add(sessionId);
          return next;
        });
      }
    },
    [catalog.currentSessionId, catalog.sessions, catalog.updateSessionStatus],
  );
  const handleSessionCompleted = useCallback(
    (sessionId: string) => {
      if (catalog.currentSessionId === sessionId) return;
      setUnreadSessionIds((current) => {
        if (current.has(sessionId)) return current;
        const next = new Set(current);
        next.add(sessionId);
        return next;
      });
    },
    [catalog.currentSessionId],
  );
  const navigation = useNavigationState();
  const feed = useSessionFeed({
    client,
    currentSessionId: catalog.currentSessionId,
    refreshSessions: catalog.refreshSessions,
    onSessionStatusChanged: handleSessionStatusChanged,
    onSessionCompleted: handleSessionCompleted,
    onError: setSessionError,
  });
  const latestTurnId = useMemo(
    () => [...feed.messages].reverse().find((message) => message.role === "user")?.id ?? null,
    [feed.messages],
  );
  const review = useSessionDiff(client, catalog.currentSessionId, feed.toolCalls, latestTurnId, active && !feed.loading);
  const previewWorkspacePath =
    catalog.currentSession?.workingDirectory ?? catalog.currentWorkspace?.path;
  const preview = useFilePreview(previewWorkspacePath, catalog.currentSessionId, catalog.currentWorkspacePaths, client, desktop?.getFilePreviewCache(client.sshHost), setError);
  const stopCurrentTurnForUpdate = useCallback(
    async (expectedSessionId?: string | null) => {
      const currentSessionId = catalog.currentSessionId;
      if (!currentSessionId || (expectedSessionId !== undefined && currentSessionId !== expectedSessionId)) {
        throw new Error("当前会话已切换，请先打开正在执行的会话。");
      }
      await cancelSessionTurnAndWait(client, currentSessionId);
    },
    [catalog.currentSessionId, client],
  );
  const isCurrentTaskActive = useCallback(
    () => (catalog.currentSession ? isSessionRunning(catalog.currentSession.status) : false),
    [catalog.currentSession?.status],
  );
  const getCurrentSessionId = useCallback(
    () => catalog.currentSessionId,
    [catalog.currentSessionId],
  );
  const updater = useAppUpdater(
    client,
    setConnectionError,
    desktop?.setTransportPaused,
    stopCurrentTurnForUpdate,
    isCurrentTaskActive,
    getCurrentSessionId,
  );
  const scopedConnection = useDaemonConnection({
    client,
    refreshWorkspaces: catalog.refreshWorkspaces,
    refreshSessions: catalog.refreshSessions,
    onError: setConnectionError,
    paused: updater.state.phase === "installing" || Boolean(desktop && !client.sshHost),
  });
  const [approvalMode, changeApprovalMode] = useState<ApprovalMode>("fullAccess");
  const resetApprovalMode = useCallback(() => changeApprovalMode("fullAccess"), []);
  useEffect(() => {
    resetApprovalMode();
  }, [catalog.currentSessionId, catalog.selectedWorkspaceId, resetApprovalMode]);
  const connection = {
    ...(desktop && !client.sshHost ? desktop.connection : scopedConnection),
    approvalMode,
    changeApprovalMode,
  };
  useEffect(() => {
    if (!active || !connection.connected || connection.providerConfigured !== false) return;
    let disposed = false;
    let inFlight = false;
    let timer: ReturnType<typeof setTimeout> | undefined;
    const schedule = () => {
      if (!disposed) timer = setTimeout(() => { void refresh(); }, 30_000);
    };
    const refresh = async () => {
      if (disposed || inFlight) return;
      clearTimeout(timer);
      if (document.visibilityState === "hidden") return;
      inFlight = true;
      let configured = false;
      try {
        configured = await connection.refreshProviderConfiguration();
      } catch {
        // Keep the existing blocked state; a later foreground/recheck can recover.
      } finally {
        inFlight = false;
        if (!configured) schedule();
      }
    };
    const onVisibility = () => {
      if (document.visibilityState === "hidden") clearTimeout(timer);
      else void refresh();
    };
    // settings.update has no broadcast event. Recheck only while setup is missing,
    // with one request at a time, and stop completely once configuration is found.
    schedule();
    document.addEventListener("visibilitychange", onVisibility);
    window.addEventListener("focus", refresh);
    return () => {
      disposed = true;
      clearTimeout(timer);
      document.removeEventListener("visibilitychange", onVisibility);
      window.removeEventListener("focus", refresh);
    };
  }, [active, connection.connected, connection.providerConfigured, connection.refreshProviderConfiguration]);
  const ensureProviderConfigured = useCallback(async () => {
    if (client.mode !== "local" && !client.sshHost) return true;
    try {
      const configured = connection.providerConfigured === true
        || await connection.refreshProviderConfiguration();
      if (configured) return true;
      return false;
    } catch (error) {
      setConnectionError(`无法检查模型服务设置：${errorMessage(error)}`);
      return false;
    }
  }, [client.mode, connection.providerConfigured, connection.refreshProviderConfiguration]);
  const navigationActions = useNavigationActions(catalog, navigation, feed, resetApprovalMode);
  const openRemoteFolder = useCallback(() => navigation.setShowRemoteFolder(true), [navigation.setShowRemoteFolder]);
  const workspaceActions = useWorkspaceActions(client, catalog, setError, openRemoteFolder);
  const lifecycle = useSessionLifecycleActions(
    client,
    catalog,
    navigation,
    feed,
    markSessionSeen,
    setSessionError,
    active,
  );
  const loadProcess = useProcessLoader(client, catalog.currentSessionId, catalog.navigationEpoch, feed);
  const destinationRevision = useRef(-1);
  useEffect(() => {
    if (!active || !desktop || desktop.host !== client.sshHost || !connection.connected || destinationRevision.current === desktop.destination.revision) return;
    destinationRevision.current = desktop.destination.revision;
    const target = desktop.destination;
    if (target.sessionId) void lifecycle.openSession(target.sessionId);
    else if (target.workspaceId) {
      navigationActions.selectWorkspace(target.workspaceId);
      if (target.action === "edit") navigation.setEditingWorkspaceId(target.workspaceId);
      if (target.action === "create") void lifecycle.createSession(target.workspaceId);
    } else navigationActions.newChat();
  }, [active, client, desktop, connection.connected, lifecycle, navigationActions, navigation]);
  useEffect(() => {
    desktop?.rememberNavigation(client.sshHost, { workspaceId: catalog.selectedWorkspaceId, sessionId: catalog.currentSessionId });
  }, [desktop?.rememberNavigation, client, catalog.selectedWorkspaceId, catalog.currentSessionId]);
  const companionNavigation = useCompanionNavigation({
    client, catalog, navigation, active, connectionEpoch: connection.connectionEpoch,
    openSession: lifecycle.openSession, selectWorkspace: navigationActions.selectWorkspace, setError,
  });
  const turnActions = useTurnActions(
    client,
    catalog,
    lifecycle,
    setError,
    sessionModel,
    ensureProviderConfigured,
    approvalMode,
  );
  const interactionActions = useInteractionActions(client, setError, review.filesRestored);
  const lastResyncedConnection = useRef(0);
  useEffect(() => {
    if (!active) return;
    const sessionId = catalog.currentSessionId;
    const epoch = connection.connectionEpoch;
    if (epoch === 0 || epoch === lastResyncedConnection.current) return;
    lastResyncedConnection.current = epoch;
    if (!sessionId) return;
    void lifecycle.syncSession(sessionId).catch((cause) => setError(errorMessage(cause)));
  }, [active, catalog.currentSessionId, connection.connectionEpoch, lifecycle, setError]);
  const busy =
    catalog.currentSession?.status === "running" ||
    catalog.currentSession?.status === "waiting_approval";

  return {
    client,
    sessionModel,
    companionVoiceRequest: companionNavigation.voiceRequest,
    error: connectionError ?? desktop?.error ?? sessionError,
    setError,
    dismissError: () => { setConnectionError(null); desktop?.clearError(); setError(null); },
    busy,
    catalog,
    unreadSessionIds,
    markSessionSeen,
    markSessionUnread,
    markAllSessionsRead,
    navigation,
    feed,
    review,
    preview,
    connection,
    updater,
    actions: {
      companionVoiceHandled: companionNavigation.voiceHandled,
      ...navigationActions,
      ...workspaceActions,
      ...lifecycle,
      loadProcess,
      ...turnActions,
      ...interactionActions,
    },
  };
}

export type MiniqAppController = ReturnType<typeof useMiniqApp>;
