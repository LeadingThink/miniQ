// @vitest-environment jsdom
import { act, cleanup, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { RpcClient } from "../rpc";
import type { DaemonEvent } from "../types";
import { useSessionFeed, type LoadedSessionFeed } from "./useSessionFeed";
import { useSessionError } from "./useSessionError";

const frames = new Map<number, FrameRequestCallback>();
let nextFrame = 0;
beforeEach(() => {
  frames.clear();
  vi.stubGlobal("requestAnimationFrame", (callback: FrameRequestCallback) => {
    frames.set(++nextFrame, callback);
    return nextFrame;
  });
  vi.stubGlobal("cancelAnimationFrame", (frame: number) => frames.delete(frame));
});
afterEach(() => { cleanup(); vi.unstubAllGlobals(); });

function flushFrames() {
  act(() => {
    const pending = [...frames.values()];
    frames.clear();
    for (const callback of pending) callback(0);
  });
}

const snapshot: LoadedSessionFeed = {
  messages: [
    {
      id: "m-a",
      sessionId: "a",
      role: "user",
      content: "only a",
      createdAt: "2026-09-07",
    },
  ],
  toolCalls: [
    {
      id: "tool-a",
      sessionId: "a",
      toolName: "agent_run",
      input: {},
      status: "running",
      createdAt: "2026-09-07",
    },
  ],
  plan: [{ content: "a plan", status: "in_progress" }],
  artifacts: [],
  approvals: [],
  questions: [],
  queue: [],
  streamingText: "a streaming",
  turnProgress: null,
};

function setup() {
  const listeners = new Set<(event: DaemonEvent) => void>();
  const statuses = new Set<(connected: boolean) => void>();
  const client = {
    onStatus: (listener: (connected: boolean) => void) => { statuses.add(listener); return () => statuses.delete(listener); },
    onResync: () => () => {},
    onEvent: (listener: (event: DaemonEvent) => void) => {
      listeners.add(listener);
      return () => listeners.delete(listener);
    },
  } as unknown as RpcClient;
  const onError = vi.fn();
  const onSessionCompleted = vi.fn();
  let renders = 0;
  const hook = renderHook(
    ({ id }: { id: string | null }) => {
      renders += 1;
      return useSessionFeed({
        client,
        currentSessionId: id,
        onError,
        onSessionCompleted,
        refreshSessions: vi.fn(),
        onSessionStatusChanged: vi.fn(),
      });
    },
    { initialProps: { id: "a" as string | null } }
  );
  return {
    ...hook,
    onError,
    onSessionCompleted,
    renders: () => renders,
    status: (connected: boolean) => act(() => statuses.forEach((listener) => listener(connected))),
    emit: (event: DaemonEvent) =>
      act(() => listeners.forEach((listener) => listener(event))),
  };
}

it("keeps total timing across phase changes and completed history while isolating sessions", () => {
  const hook = setup();
  act(() => hook.result.current.load("a", snapshot));
  const startedAt = "2026-09-20T00:00:00Z";
  hook.emit({ type: "turn_timing_changed", sessionId: "a", messageId: "m-a", timing: { startedAt, status: "running" } });
  hook.emit({ type: "turn_progress_changed", sessionId: "a", progress: { startedAt: "2026-09-20T00:00:40Z", phase: "waiting_retry" } });
  expect(hook.result.current.latestTurnTiming?.timing.startedAt).toBe(startedAt);
  const finished = { startedAt, status: "completed" as const, completedAt: "2026-09-20T00:01:00Z", elapsedMs: 60_000 };
  hook.emit({ type: "turn_timing_changed", sessionId: "a", messageId: "m-a", timing: finished });
  hook.emit({ type: "turn_completed", sessionId: "a" });
  expect(hook.result.current.latestTurnTiming?.timing).toEqual(finished);
  expect(hook.result.current.messages[0].turnTiming).toEqual(finished);
  hook.rerender({ id: "b" });
  expect(hook.result.current.latestTurnTiming).toBeNull();
});

it("merges an optional turn_completed summary into the turn timing", () => {
  const hook = setup();
  act(() => hook.result.current.load("a", snapshot));
  const finished = { startedAt: "2026-09-20T00:00:00Z", status: "completed" as const, completedAt: "2026-09-20T00:01:00Z" };
  hook.emit({ type: "turn_timing_changed", sessionId: "a", messageId: "m-a", timing: finished });
  const summary = { toolCalls: 12, failedToolCalls: 1, filesChanged: 2, durationMs: 60_000, status: "completed" as const };
  hook.emit({ type: "turn_completed", sessionId: "a", summary });
  expect(hook.result.current.latestTurnTiming?.timing).toEqual({ ...finished, summary });
  expect(hook.result.current.messages[0].turnTiming).toEqual({ ...finished, summary });
  const failed = { toolCalls: 3, failedToolCalls: 2, filesChanged: 0, status: "failed" as const };
  hook.emit({ type: "turn_failed", sessionId: "a", error: "boom", summary: failed });
  expect(hook.result.current.latestTurnTiming?.timing.summary).toEqual(failed);
});

it("uses daemon tool timestamps when events are received or replayed much later", () => {
  const hook = setup();
  act(() => hook.result.current.load("a", snapshot));
  hook.emit({ type: "tool_call_started", sessionId: "a", toolCallId: "delayed", toolName: "file_read", input: {}, createdAt: "2026-09-01T00:00:00Z" });
  hook.emit({ type: "tool_call_finished", sessionId: "a", toolCallId: "delayed", status: "succeeded", completedAt: "2026-09-01T00:00:05Z" });
  expect(hook.result.current.toolCalls.find((call) => call.id === "delayed")).toMatchObject({
    createdAt: "2026-09-01T00:00:00Z", completedAt: "2026-09-01T00:00:05Z",
  });
});

it("a new session immediately has no prior messages, tasks or streaming text", () => {
  const hook = setup();
  act(() => hook.result.current.load("a", snapshot));
  expect(hook.result.current.toolCalls).toHaveLength(1);
  hook.rerender({ id: null });
  expect(hook.result.current.messages).toEqual([]);
  expect(hook.result.current.toolCalls).toEqual([]);
  expect(hook.result.current.plan).toEqual([]);
  expect(hook.result.current.streamingText).toBe("");
});

it("reconciles events that arrived while a snapshot was in flight exactly once", () => {
  const hook = setup();
  const cursor = (sequence: number) => ({ epoch: "run", sequence });
  const delta = (sequence: number, text: string): DaemonEvent => ({type:"assistant_delta", sessionId:"a", messageId:"m", delta:text, eventCursor:cursor(sequence)});
  act(() => hook.result.current.reset("a"));
  hook.emit(delta(10, "in snapshot"));
  hook.emit(delta(11, " after snapshot"));
  act(() => hook.result.current.load("a", {...snapshot, streamingText:"in snapshot", eventCursor:cursor(10)}));
  hook.emit(delta(11, " after snapshot"));
  expect(hook.result.current.streamingText).toBe("in snapshot after snapshot");
});

it("replaces an edited message and removes its old continuation", () => {
  const hook = setup();
  act(() => hook.result.current.load("a", {
    ...snapshot,
    messages: [
      snapshot.messages[0],
      { id: "m-old", sessionId: "a", role: "assistant", content: "old answer", createdAt: "2026-09-08" },
    ],
    artifacts: [{ id: "artifact-old", sessionId: "a", path: "old.txt", kind: "file", title: "old", createdAt: "2026-09-08" }],
  }));

  hook.emit({
    type: "session_rewritten",
    sessionId: "a",
    message: { ...snapshot.messages[0], content: "edited" },
    removedMessageIds: ["m-old"],
    removedToolCallIds: ["tool-a"],
    removedArtifactIds: ["artifact-old"],
  });

  expect(hook.result.current.messages).toEqual([{ ...snapshot.messages[0], content: "edited" }]);
  expect(hook.result.current.toolCalls).toEqual([]);
  expect(hook.result.current.artifacts).toEqual([]);
  expect(hook.result.current.plan).toEqual([]);
  expect(hook.result.current.streamingText).toBe("");
});

it("buffers reconnect events so they cannot advance past missing replay data", () => {
  const hook = setup();
  const cursor = (sequence: number) => ({epoch:"run", sequence});
  const delta = (sequence: number, text: string): DaemonEvent => ({type:"assistant_delta", sessionId:"a", messageId:"m", delta:text, eventCursor:cursor(sequence)});
  act(() => hook.result.current.load("a", {...snapshot, streamingText:"one", eventCursor:cursor(1)}));
  hook.status(false);
  hook.status(true);
  hook.emit(delta(3, "three"));
  expect(hook.result.current.eventCursor).toEqual(cursor(1));
  act(() => hook.result.current.applyReplay("a", [delta(2, "two"), delta(3, "three")], cursor(3)));
  expect(hook.result.current.streamingText).toBe("onetwothree");
  expect(hook.result.current.buffered).toEqual([]);
});

it("late snapshots and events cannot put session A tasks into B", () => {
  const hook = setup();
  const load = hook.result.current.load;
  hook.rerender({ id: "b" });
  hook.emit({
    type: "assistant_delta",
    sessionId: "b",
    messageId: "b-stream",
    delta: "b live",
  });
  act(() => load("a", snapshot));
  hook.emit({ type: "plan_updated", sessionId: "a", tasks: snapshot.plan });
  flushFrames();
  expect(hook.result.current.streamingText).toBe("b live");
  expect(hook.result.current.plan).toEqual([]);
  expect(hook.result.current.toolCalls).toEqual([]);
});

it("background failures keep their original session identity", () => {
  const hook = setup();
  hook.rerender({ id: "b" });
  hook.emit({ type: "turn_failed", sessionId: "a", error: "a failed" });
  expect(hook.onError).toHaveBeenCalledWith("a", "a failed");
  expect(hook.onSessionCompleted).toHaveBeenCalledWith("a");
  expect(hook.result.current.streamingText).toBe("");
});

it("does not surface a top error banner when a turn is cancelled by the user", () => {
  const hook = setup();
  act(() => hook.result.current.load("a", snapshot));
  hook.emit({
    type: "turn_failed",
    sessionId: "a",
    error: "cancelled",
    summary: { toolCalls: 2, failedToolCalls: 0, filesChanged: 0, status: "cancelled" },
  });
  expect(hook.onError).not.toHaveBeenCalled();
  expect(hook.result.current.lastTurn?.status).toBe("cancelled");
  expect(hook.result.current.streamingText).toBe("");
});

it("retry replaces only interrupted output and remains isolated across sessions and reloads", () => {
  const hook = setup();
  act(() => hook.result.current.load("a", snapshot));
  hook.emit({ type: "assistant_replaced", sessionId: "b", messageId: "b-stream", text: "other" });
  expect(hook.result.current.streamingText).toBe("a streaming");
  hook.emit({ type: "assistant_replaced", sessionId: "a", messageId: "a-stream", text: "committed" });
  hook.emit({ type: "assistant_delta", sessionId: "a", messageId: "a-stream", delta: "\n\nrecovered" });
  flushFrames();
  expect(hook.result.current.streamingText).toBe("committed\n\nrecovered");
  expect(hook.result.current.toolCalls).toEqual(snapshot.toolCalls);
  expect(hook.result.current.messages).toEqual(snapshot.messages);
  act(() => hook.result.current.load("a", { ...snapshot, streamingText: "committed\n\nrecovered" }));
  expect(hook.result.current.streamingText).toBe("committed\n\nrecovered");
});

it("unrecognized wire events cannot corrupt the current feed", () => {
  const hook = setup();
  act(() => hook.result.current.load("a", snapshot));
  hook.emit({ type: "future_event", sessionId: "a" } as unknown as DaemonEvent);
  expect(hook.result.current.streamingText).toBe(snapshot.streamingText);
  expect(hook.result.current.messages).toEqual(snapshot.messages);
});

it("late action failures stay in their originating session, including drafts", () => {
  const hook = renderHook(({ id }) => useSessionError(id), {
    initialProps: { id: "a" },
  });
  const failA = hook.result.current[1];
  hook.rerender({ id: "b" });
  act(() => failA("a failed after navigation"));
  expect(hook.result.current[0]).toBeNull();
  act(() => hook.result.current[1]("b failed"));
  hook.rerender({ id: "draft:workspace" });
  expect(hook.result.current[0]).toBeNull();
  hook.rerender({ id: "a" });
  expect(hook.result.current[0]).toBe("a failed after navigation");
  act(() => hook.result.current[1](null));
  hook.rerender({ id: "b" });
  expect(hook.result.current[0]).toBe("b failed");
});

it("anchors plans to their turn, replaces within a turn and drops rewritten turns", () => {
  const hook = setup();
  act(() => hook.result.current.load("a", { ...snapshot, turnPlans: [] }));
  const task = (content: string) => [{ content, status: "pending" as const }];
  hook.emit({ type: "plan_updated", sessionId: "a", tasks: task("first"), anchorMessageId: "m-a" });
  hook.emit({ type: "plan_updated", sessionId: "a", tasks: task("replaced"), anchorMessageId: "m-a" });
  hook.emit({ type: "plan_updated", sessionId: "a", tasks: task("later"), anchorMessageId: "m-b" });
  expect(hook.result.current.turnPlans.map((plan) => [plan.anchorMessageId, plan.tasks[0].content])).toEqual([
    ["m-a", "replaced"],
    ["m-b", "later"],
  ]);
  hook.emit({
    type: "session_rewritten",
    sessionId: "a",
    message: { id: "m-a", sessionId: "a", role: "user", content: "edited", createdAt: "2026-09-07" },
    removedMessageIds: ["m-b"],
    removedToolCallIds: [],
    removedArtifactIds: [],
  });
  expect(hook.result.current.turnPlans).toEqual([]);
});

it("applies a frame's streamed deltas in one render, after earlier events and before later ones", () => {
  const hook = setup();
  act(() => hook.result.current.load("a", { ...snapshot, streamingText: "" }));
  const delta = (text: string): DaemonEvent => ({ type: "assistant_delta", sessionId: "a", messageId: "m", delta: text });
  const before = hook.renders();
  for (const text of ["一", "二", "三", "四"]) hook.emit(delta(text));
  expect(hook.result.current.streamingText).toBe("");
  expect(frames.size).toBe(1);
  flushFrames();
  expect(hook.result.current.streamingText).toBe("一二三四");
  expect(hook.renders() - before).toBe(1);

  // A created message must not be overtaken by deltas that preceded it.
  hook.emit(delta("五"));
  hook.emit({ type: "message_created", sessionId: "a", message: { id: "reply", sessionId: "a", role: "assistant", content: "一二三四五", createdAt: "2026-09-08" } });
  expect(frames.size).toBe(0);
  expect(hook.result.current.streamingText).toBe("");
  expect(hook.result.current.messages.at(-1)?.id).toBe("reply");
});

it("drops deltas still pending for a session the view has left", () => {
  const hook = setup();
  act(() => hook.result.current.load("a", { ...snapshot, streamingText: "" }));
  hook.emit({ type: "assistant_delta", sessionId: "a", messageId: "m", delta: "late a" });
  hook.rerender({ id: "b" });
  flushFrames();
  expect(hook.result.current.streamingText).toBe("");
  hook.rerender({ id: "a" });
  expect(hook.result.current.streamingText).toBe("");
});


it("restores, batches and replaces thinking separately from answer text", () => {
  const hook = setup();
  act(() => hook.result.current.load("a", { ...snapshot, streamingText: "", streamingReasoning: "已收到" }));
  hook.emit({ type: "assistant_reasoning_delta", sessionId: "a", messageId: "m", delta: "的思考" });
  flushFrames();
  expect(hook.result.current.streamingReasoning).toBe("已收到的思考");
  expect(hook.result.current.streamingText).toBe("");
  hook.emit({ type: "assistant_reasoning_replaced", sessionId: "a", messageId: "m", text: "" });
  hook.emit({ type: "assistant_reasoning_delta", sessionId: "a", messageId: "m", delta: "新思考" });
  hook.emit({ type: "assistant_delta", sessionId: "a", messageId: "m", delta: "答案" });
  flushFrames();
  expect(hook.result.current.streamingReasoning).toBe("新思考");
  expect(hook.result.current.streamingText).toBe("答案");
  hook.emit({ type: "message_created", sessionId: "a", message: {
    id: "m", sessionId: "a", role: "assistant", content: "答案", reasoning: "新思考", createdAt: "2026-11-06",
  } });
  expect(hook.result.current.streamingReasoning).toBe("");
  expect(hook.result.current.messages.at(-1)?.reasoning).toBe("新思考");
  hook.rerender({ id: "b" });
  expect(hook.result.current.streamingReasoning).toBe("");
});
