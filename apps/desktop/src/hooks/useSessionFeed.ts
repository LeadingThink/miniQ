import { useCallback, useEffect, useReducer, useRef } from "react";
import type { RpcClient } from "../rpc";
import type {
  Approval,
  Artifact,
  DaemonEvent,
  Message,
  PlanTask,
  TurnPlan,
  Question,
  QueuedMessage,
  SessionStatus,
  ToolCall,
  TurnProgress,
  HistoryPage,
  HistoryCursor,
  ProcessSummary,
  EventCursor,
  AnchoredTurnTiming,
  SessionGoal,
  SessionTurnOutcome,
} from "../types";
import {
  mergeByTime, summariesByKey, withProcessPage, withoutKeys, type ProcessLoad,
} from "../processRecords";

export interface PendingApproval {
  approval: Approval;
  toolName: string;
  input: unknown;
}

interface SessionFeedState {
  lastTurn: SessionTurnOutcome | null;
  latestTurnTiming: AnchoredTurnTiming | null;
  eventCursor: EventCursor | null;
  buffered: ReceivedEvent[];
  loading: boolean;
  syncing: boolean;
  nextCursor: HistoryCursor | null;
  /** Folded work of each loaded turn, by `processKey`; its records load on demand. */
  processSummaries: Record<string, ProcessSummary>;
  processLoads: Record<string, ProcessLoad>;
  messages: Message[];
  toolCalls: ToolCall[];
  approvals: PendingApproval[];
  questions: Question[];
  plan: PlanTask[];
  turnPlans: TurnPlan[];
  artifacts: Artifact[];
  queue: QueuedMessage[];
  streamingText: string;
  streamingReasoning: string;
  turnProgress: TurnProgress | null;
  goal: SessionGoal | null;
}

export interface LoadedSessionFeed {
  lastTurn?: SessionTurnOutcome | null;
  latestTurnTiming?: AnchoredTurnTiming | null;
  eventCursor?: EventCursor | null;
  nextCursor?: HistoryCursor | null;
  processSummaries?: ProcessSummary[];
  messages: Message[];
  toolCalls: ToolCall[];
  artifacts: Artifact[];
  plan: PlanTask[];
  turnPlans?: TurnPlan[];
  queue: QueuedMessage[];
  approvals: PendingApproval[];
  questions: Question[];
  streamingText: string;
  streamingReasoning?: string;
  turnProgress: TurnProgress | null;
  goal?: SessionGoal | null;
}

type SessionFeedAction =
  | { kind: "reset" }
  | { kind: "load_failed" }
  | { kind: "begin_sync" }
  | { kind: "prepend"; page: HistoryPage }
  | { kind: "process_records"; key: string; page: HistoryPage }
  | { kind: "replay"; events: DaemonEvent[]; cursor: EventCursor }
  | { kind: "load"; feed: LoadedSessionFeed }
  | { kind: "daemon"; events: ReceivedEvent[] };

interface ReceivedEvent {
  event: DaemonEvent;
  receivedAt: string;
}

interface ScopedFeed {
  sessionId: string | null;
  feed: SessionFeedState;
}

export function isCancelledTurnEvent(event: DaemonEvent): boolean {
  return (
    event.type === "turn_failed"
    && (event.error === "cancelled" || event.summary?.status === "cancelled")
  );
}

const EMPTY_FEED: SessionFeedState = {
  lastTurn: null,
  latestTurnTiming: null,
  eventCursor: null,
  buffered: [],
  loading: false,
  syncing: false,
  nextCursor: null,
  processSummaries: {},
  processLoads: {},
  messages: [],
  toolCalls: [],
  approvals: [],
  questions: [],
  plan: [],
  turnPlans: [],
  artifacts: [],
  queue: [],
  streamingText: "",
  streamingReasoning: "",
  turnProgress: null,
  goal: null,
};

function upsertTurnPlan(turns: TurnPlan[], next: TurnPlan): TurnPlan[] {
  const index = turns.findIndex((turn) => turn.anchorMessageId === next.anchorMessageId);
  if (index < 0) return [...turns, next];
  return turns.map((turn, position) => (position === index ? next : turn));
}

function updateFinishedToolCall(
  toolCalls: ToolCall[],
  event: Extract<DaemonEvent, { type: "tool_call_finished" }>,
  receivedAt: string,
): ToolCall[] {
  if (!toolCalls.some((toolCall) => toolCall.id === event.toolCallId)) {
    return toolCalls;
  }
  return toolCalls.map((toolCall) =>
    toolCall.id === event.toolCallId
      ? {
          ...toolCall,
          status: event.status,
          output: event.output,
          payloadDeferred: event.payloadDeferred,
          completedAt: event.completedAt ?? receivedAt,
        }
      : toolCall,
  );
}

function reduceDaemonEvent(
  state: SessionFeedState,
  event: DaemonEvent,
  receivedAt: string,
): SessionFeedState {
  switch (event.type) {
    case "message_created":
      return {
        ...state,
        messages: state.messages.some(
          (message) => message.id === event.message.id,
        )
          ? state.messages
          : [...state.messages, event.message],
        streamingText:
          event.message.role === "assistant" ? "" : state.streamingText,
        streamingReasoning: event.message.role === "assistant" ? "" : state.streamingReasoning,
        plan: event.message.role === "user" ? [] : state.plan,
        turnProgress: event.message.role === "user" ? null : state.turnProgress,
        latestTurnTiming: event.message.role === "user" ? null : state.latestTurnTiming,
        lastTurn: event.message.role === "user" ? null : state.lastTurn,
      };
    case "session_rewritten": {
      const removedMessages = new Set(event.removedMessageIds);
      const removedToolCalls = new Set(event.removedToolCallIds);
      const removedArtifacts = new Set(event.removedArtifactIds);
      return {
        ...state,
        messages: state.messages
          .filter((message) => !removedMessages.has(message.id))
          .map((message) =>
            message.id === event.message.id ? event.message : message,
          ),
        toolCalls: state.toolCalls.filter(
          (toolCall) => !removedToolCalls.has(toolCall.id),
        ),
        artifacts: state.artifacts.filter(
          (artifact) => !removedArtifacts.has(artifact.id),
        ),
        approvals: [],
        questions: [],
        plan: [],
        turnPlans: state.turnPlans.filter(
          (turn) => !removedMessages.has(turn.anchorMessageId) && turn.anchorMessageId !== event.message.id,
        ),
        // The rewritten turn's folded work is gone with its records.
        processSummaries: withoutKeys(state.processSummaries, [...removedMessages, event.message.id]),
        processLoads: withoutKeys(state.processLoads, [...removedMessages, event.message.id]),
        streamingText: "",
        streamingReasoning: "",
        turnProgress: null,
        latestTurnTiming: null,
        lastTurn: null,
      };
    }
    case "turn_progress_changed":
      return { ...state, turnProgress: event.progress };
    case "turn_timing_changed":
      return {
        ...state,
        lastTurn: event.timing.status === "running" ? null : state.lastTurn,
        latestTurnTiming: { messageId: event.messageId, timing: event.timing },
        messages: state.messages.map((message) => message.id === event.messageId
          ? { ...message, turnTiming: event.timing } : message),
      };
    case "assistant_reasoning_delta":
      return { ...state, streamingReasoning: state.streamingReasoning + event.delta };
    case "assistant_reasoning_replaced":
      return { ...state, streamingReasoning: event.text };
    case "assistant_delta":
      return { ...state, streamingText: state.streamingText + event.delta };
    case "assistant_replaced":
      return { ...state, streamingText: event.text };
    case "tool_call_started":
      return {
        ...state,
        toolCalls: [
          ...state.toolCalls.filter(
            (toolCall) => toolCall.id !== event.toolCallId,
          ),
          {
            id: event.toolCallId,
            sessionId: event.sessionId,
            agentId: event.agentId,
            toolName: event.toolName,
            input: event.input,
            payloadDeferred: event.payloadDeferred,
            live: true,
            status: "running",
            createdAt: event.createdAt ?? receivedAt,
          },
        ],
      };
    case "tool_call_finished":
      return {
        ...state,
        toolCalls: updateFinishedToolCall(state.toolCalls, event, receivedAt),
        approvals: state.approvals.filter(
          (item) => item.approval.toolCallId !== event.toolCallId,
        ),
      };
    case "approval_requested":
      return state.approvals.some(
        (item) => item.approval.id === event.approval.id,
      )
        ? state
        : {
            ...state,
            approvals: [
              ...state.approvals,
              {
                approval: event.approval,
                toolName: event.toolName,
                input: event.input,
              },
            ],
          };
    case "approval_resolved":
      return {
        ...state,
        approvals: state.approvals.filter(
          (item) => item.approval.id !== event.approval.id,
        ),
      };
    case "plan_updated":
      return {
        ...state,
        plan: event.tasks,
        turnPlans: event.anchorMessageId
          ? upsertTurnPlan(state.turnPlans, { anchorMessageId: event.anchorMessageId, tasks: event.tasks })
          : state.turnPlans,
      };
    case "question_requested":
      return state.questions.some(
        (question) => question.id === event.question.id,
      )
        ? state
        : { ...state, questions: [...state.questions, event.question] };
    case "question_resolved":
      return {
        ...state,
        questions: state.questions.filter(
          (question) => question.id !== event.questionId,
        ),
      };
    case "artifact_created":
      return state.artifacts.some(
        (artifact) => artifact.id === event.artifact.id,
      )
        ? state
        : { ...state, artifacts: [...state.artifacts, event.artifact] };
    case "turn_completed":
    case "turn_failed": {
      const latest = state.latestTurnTiming;
      const anchorMessageId = latest?.messageId
        ?? [...state.messages].reverse().find((message) => message.role === "user")?.id;
      const cancelled = isCancelledTurnEvent(event);
      const lastTurn = anchorMessageId ? {
        anchorMessageId,
        status: event.type === "turn_completed" ? "completed" : cancelled ? "cancelled" : "failed",
        ...(event.type === "turn_failed" ? { error: event.error } : {}),
      } : null;
      if (!event.summary || !latest) return { ...state, lastTurn, streamingText: "", streamingReasoning: "", turnProgress: null };
      const timing = { ...latest.timing, summary: event.summary };
      return {
        ...state,
        lastTurn,
        streamingText: "",
        streamingReasoning: "",
        turnProgress: null,
        latestTurnTiming: { messageId: latest.messageId, timing },
        messages: state.messages.map((message) => message.id === latest.messageId
          ? { ...message, turnTiming: { ...(message.turnTiming ?? latest.timing), summary: event.summary } } : message),
      };
    }
    case "session_goal_changed":
      return { ...state, goal: event.goal };
    case "queue_changed":
      return { ...state, queue: event.queue };
    case "session_status_changed":
    case "model_settings_changed":
    case "context_compacted":
    case "session_deleted":
    case "workspace_deleted":
    case "session_renamed":
    case "workspace_renamed":
    case "workspace_updated":
    case "plugins_changed":
    case "settings_load_failed":
    case "session_pinned_changed":
    case "session_archived_changed":
      return state;
    default:
      return state;
  }
}

function sessionFeedReducer(
  state: SessionFeedState,
  action: SessionFeedAction,
): SessionFeedState {
  if (action.kind === "reset") return { ...EMPTY_FEED, loading: true };
  if (action.kind === "load_failed")
    return {
      ...state,
      loading: false,
      syncing: false,
      eventCursor: null,
      buffered: [],
    };
  if (action.kind === "begin_sync") return { ...state, syncing: true };
  if (action.kind === "prepend")
    return {
      ...state,
      messages: mergeHistory(action.page.messages, state.messages),
      toolCalls: mergeHistory(action.page.toolCalls, state.toolCalls),
      nextCursor: action.page.nextCursor,
      processSummaries: { ...state.processSummaries, ...summariesByKey(action.page.processSummaries) },
    };
  if (action.kind === "process_records")
    return {
      ...state,
      messages: mergeByTime(state.messages, action.page.messages),
      toolCalls: mergeByTime(state.toolCalls, action.page.toolCalls),
      processLoads: withProcessPage(state.processLoads, action.key, action.page),
    };
  if (action.kind === "load") {
    let loaded: SessionFeedState = {
      ...EMPTY_FEED,
      eventCursor: action.feed.eventCursor ?? null,
      nextCursor: action.feed.nextCursor ?? null,
      processSummaries: summariesByKey(action.feed.processSummaries),
      messages: action.feed.messages,
      toolCalls: action.feed.toolCalls,
      artifacts: action.feed.artifacts,
      plan: action.feed.plan,
      turnPlans: action.feed.turnPlans ?? [],
      queue: action.feed.queue,
      approvals: action.feed.approvals,
      questions: action.feed.questions,
      streamingText: action.feed.streamingText,
      streamingReasoning: action.feed.streamingReasoning ?? "",
      turnProgress: action.feed.turnProgress,
      goal: action.feed.goal ?? null,
      latestTurnTiming: action.feed.latestTurnTiming ?? null,
      lastTurn: action.feed.lastTurn ?? null,
    };
    for (const item of state.buffered)
      loaded = applySequencedEvent(loaded, item.event, item.receivedAt);
    return loaded;
  }
  if (action.kind === "replay") {
    let loaded: SessionFeedState = { ...state, syncing: false, buffered: [] };
    const pending = [
      ...action.events.map((event) => ({
        event,
        receivedAt: new Date().toISOString(),
      })),
      ...state.buffered,
    ].sort(
      (a, b) =>
        (a.event.eventCursor?.sequence ?? 0) -
        (b.event.eventCursor?.sequence ?? 0),
    );
    for (const { event, receivedAt } of pending)
      loaded = applySequencedEvent(loaded, event, receivedAt);
    const cursor = loaded.eventCursor;
    return {
      ...loaded,
      eventCursor:
        cursor?.epoch === action.cursor.epoch &&
        cursor.sequence > action.cursor.sequence
          ? cursor
          : action.cursor,
    };
  }
  let next = state;
  for (const received of action.events) {
    next = next.loading || next.syncing
      ? { ...next, buffered: [...next.buffered, received] }
      : applySequencedEvent(next, received.event, received.receivedAt);
  }
  return next;
}

function applySequencedEvent(
  state: SessionFeedState,
  event: DaemonEvent,
  receivedAt: string,
): SessionFeedState {
  const cursor = event.eventCursor;
  if (
    cursor &&
    state.eventCursor?.epoch === cursor.epoch &&
    cursor.sequence <= state.eventCursor.sequence
  )
    return state;
  return {
    ...reduceDaemonEvent(state, event, receivedAt),
    eventCursor: cursor ?? state.eventCursor,
  };
}

interface SessionFeedOptions {
  client: RpcClient;
  currentSessionId: string | null;
  refreshSessions: () => Promise<void>;
  onSessionStatusChanged: (sessionId: string, status: SessionStatus) => void;
  onSessionCompleted: (sessionId: string) => void;
  onError: (sessionId: string, message: string | null) => void;
}

export function useSessionFeed(options: SessionFeedOptions) {
  const [state, dispatch] = useReducer(
    (
      state: ScopedFeed,
      action: SessionFeedAction & { sessionId: string | null },
    ): ScopedFeed => ({
      sessionId: action.sessionId,
      feed: sessionFeedReducer(
        state.sessionId === action.sessionId ? state.feed : EMPTY_FEED,
        action,
      ),
    }),
    { sessionId: null, feed: EMPTY_FEED },
  );
  const {
    client,
    currentSessionId,
    refreshSessions,
    onSessionStatusChanged,
    onSessionCompleted,
    onError,
  } = options;
  // Token deltas arrive far faster than the screen refreshes. Collect them and
  // apply each frame's deltas in one reducer pass and one render. Every other
  // event and action applies pending deltas first, so ordering is unchanged.
  const pendingDeltas = useRef<{ sessionId: string | null; events: ReceivedEvent[] } | null>(null);
  const deltaFrame = useRef<number | null>(null);
  const flushDeltas = useCallback(() => {
    if (deltaFrame.current !== null) cancelAnimationFrame(deltaFrame.current);
    deltaFrame.current = null;
    const pending = pendingDeltas.current;
    pendingDeltas.current = null;
    // Deltas for a session the view already left are reloaded with it.
    if (pending && pending.sessionId === activeSession.current)
      dispatch({ kind: "daemon", sessionId: pending.sessionId, events: pending.events });
  }, []);
  const discardDeltas = useCallback(() => {
    if (deltaFrame.current !== null) cancelAnimationFrame(deltaFrame.current);
    deltaFrame.current = null;
    pendingDeltas.current = null;
  }, []);
  const activeSession = useRef(currentSessionId);
  const renderedSession = useRef(currentSessionId);
  // reset() can select the next session before React commits its catalog state.
  // A concurrent host/connection render with the old ID must not undo that
  // selection and discard an already-returned session.open response.
  if (renderedSession.current !== currentSessionId) {
    activeSession.current = currentSessionId;
    renderedSession.current = currentSessionId;
  }

  useEffect(() => {
    const pause = () => {
      flushDeltas();
      dispatch({ kind: "begin_sync", sessionId: activeSession.current });
    };
    const offStatus = client.onStatus((connected) => {
      if (!connected) pause();
    });
    const offResync = client.onResync(pause);
    return () => {
      offStatus();
      offResync();
    };
  }, [client, flushDeltas]);

  useEffect(() => {
    return client.onEvent((event) => {
      if (activeSession.current !== currentSessionId) return;
      if (event.type === "turn_failed" && !isCancelledTurnEvent(event)) {
        onError(event.sessionId, event.error);
      }
      if (event.type === "message_created" && event.message.role === "user")
        onError(event.sessionId, null);
      // Workspace-level events have no session context.
      if (
        event.type === "browser_driver_requested" ||
        event.type === "workspace_deleted" ||
        event.type === "workspace_renamed" ||
        event.type === "workspace_updated" ||
        event.type === "global_model_settings_changed" ||
        event.type === "workspace_model_settings_changed" ||
        event.type === "plugins_changed" ||
        event.type === "settings_load_failed"
      ) {
        if (
          event.type === "browser_driver_requested" ||
          event.type === "plugins_changed" ||
          event.type === "settings_load_failed" ||
          event.type === "global_model_settings_changed" ||
          event.type === "workspace_model_settings_changed"
        )
          return;
        void refreshSessions();
        return;
      }
      // Session metadata changes that affect the sidebar list.
      if (
        event.type === "session_deleted" ||
        event.type === "session_renamed" ||
        event.type === "session_pinned_changed" ||
        event.type === "session_archived_changed"
      ) {
        void refreshSessions();
        if (event.sessionId !== currentSessionId) return;
        if (event.type === "session_deleted") return;
      }
      // Events for other sessions: only refresh sidebar on status change.
      if (event.sessionId !== currentSessionId) {
        if (event.type === "session_status_changed") {
          onSessionStatusChanged(event.sessionId, event.status);
          void refreshSessions();
        } else if (
          event.type === "turn_completed" ||
          event.type === "turn_failed"
        ) {
          onSessionCompleted(event.sessionId);
        }
        return;
      }
      if (event.type === "session_status_changed") {
        onSessionStatusChanged(event.sessionId, event.status);
      }
      const received = { event, receivedAt: new Date().toISOString() };
      if (event.type === "assistant_delta" || event.type === "assistant_reasoning_delta") {
        pendingDeltas.current ??= { sessionId: currentSessionId, events: [] };
        pendingDeltas.current.events.push(received);
        deltaFrame.current ??= requestAnimationFrame(flushDeltas);
        return;
      }
      flushDeltas();
      dispatch({ kind: "daemon", sessionId: currentSessionId, events: [received] });
    });
  }, [
    client,
    currentSessionId,
    flushDeltas,
    onError,
    onSessionCompleted,
    onSessionStatusChanged,
    refreshSessions,
  ]);

  useEffect(() => discardDeltas, [currentSessionId, discardDeltas]);

  const reset = useCallback(
    (sessionId: string | null = activeSession.current) => {
      discardDeltas();
      activeSession.current = sessionId;
      dispatch({ kind: "reset", sessionId });
    },
    [discardDeltas],
  );
  const load = useCallback((sessionId: string, feed: LoadedSessionFeed) => {
    if (sessionId !== activeSession.current) return;
    flushDeltas();
    dispatch({ kind: "load", sessionId, feed });
  }, [flushDeltas]);

  const prepend = useCallback((sessionId: string, page: HistoryPage) => {
    if (sessionId !== activeSession.current) return;
    flushDeltas();
    dispatch({ kind: "prepend", sessionId, page });
  }, [flushDeltas]);
  const mergeProcess = useCallback((sessionId: string, key: string, page: HistoryPage) => {
    if (sessionId !== activeSession.current) return;
    flushDeltas();
    dispatch({ kind: "process_records", sessionId, key, page });
  }, [flushDeltas]);
  const failLoad = useCallback((sessionId: string) => {
    if (sessionId !== activeSession.current) return;
    flushDeltas();
    dispatch({ kind: "load_failed", sessionId });
  }, [flushDeltas]);
  const applyReplay = useCallback(
    (sessionId: string, events: DaemonEvent[], cursor: EventCursor) => {
      if (sessionId !== activeSession.current) return;
      flushDeltas();
      dispatch({ kind: "replay", sessionId, events, cursor });
    },
    [flushDeltas],
  );

  return {
    ...(state.sessionId === currentSessionId ? state.feed : EMPTY_FEED),
    reset,
    load,
    prepend,
    mergeProcess,
    failLoad,
    applyReplay,
  };
}

function mergeHistory<T extends { id: string }>(older: T[], current: T[]): T[] {
  const records = new Map(older.map((record) => [record.id, record]));
  for (const record of current) records.set(record.id, record);
  return [...records.values()];
}
