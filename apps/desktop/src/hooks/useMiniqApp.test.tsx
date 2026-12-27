// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  renderHook,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { DaemonEvent } from "../types";
import { useMiniqApp } from "./useMiniqApp";
import { AppShell, getSendBlockedReason } from "../components/AppShell";
import { DEFAULT_MODEL_SETTINGS, type SessionModelSettings } from "../modelSelection";
import * as embeddedBrowser from "../embeddedBrowserDriver";

const fake = vi.hoisted(() => ({
  call: vi.fn(),
  connect: vi.fn(),
  events: new Set<(event: DaemonEvent) => void>(),
  mode: "remote" as "local" | "remote",
  providerHasApiKey: true,
}));
vi.mock("../rpc", () => ({
  RpcClient: class {
    disconnect = vi.fn();
    call = fake.call;
    connect = fake.connect;
    connected = true;
    get mode() {
      return fake.mode;
    }
    onStatus() {
      return () => {};
    }
    onResync() {
      return () => {};
    }
    onEvent(listener: (event: DaemonEvent) => void) {
      fake.events.add(listener);
      return () => fake.events.delete(listener);
    }
  },
  resolveConnection: async () => ({ kind: "local", port: 9999, token: "test" }),
}));
vi.mock("./useAppUpdater", () => ({ useAppUpdater: () => ({ state: { phase: "idle" } }) }));
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  fake.call.mockReset();
  fake.connect.mockReset();
  fake.events.clear();
});

beforeEach(() => {
  localStorage.clear();
  Element.prototype.scrollIntoView = vi.fn();
  fake.mode = "remote";
  fake.providerHasApiKey = true;
  const sessions = ["a", "b"].map((id) => ({
    id,
    workspaceId: "w",
    workingDirectory: "/workspace",
    title: id,
    status: "running",
    createdAt: "2026-09-07",
    updatedAt: "2026-09-07",
  }));
  fake.connect.mockResolvedValue(undefined);
  fake.call.mockImplementation(async (method, params) => {
    switch (method) {
      case "daemon.health":
        return { daemonVersion: "test" };
      case "settings.get":
        return {
          approvalMode: "auto",
          provider: { hasApiKey: fake.providerHasApiKey, baseUrl: "https://example.test/v1", model: "test-model", apiProtocol: "auto" },
        };
      case "workspace.list":
        return { workspaces: [{ id: "w", name: "test", path: "/workspace", additionalPaths: [] }] };
      case "session.list":
        return { sessions };
      case "session.modelGet":
        return { settings: {}, effective: {} };
      case "workspace.modelGet":
        return { settings: DEFAULT_MODEL_SETTINGS, effective: null };
      case "session.diff":
        return { files: [], additions: 0, deletions: 0 };
      case "model.describe":
        return { reasoningEfforts: [] };
      case "agent.list":
        return {
          agents:
            params.sessionId === "a"
              ? [
                  {
                    agentId: "child-a",
                    name: "A child",
                    description: "only A",
                    status: "completed",
                    createdAt: "2026-09-07",
                  },
                ]
              : [],
        };
      case "session.open":
        return {
          session: sessions.find((s) => s.id === params.sessionId),
          messages: [],
          toolCalls: [
            {
              id: `tool-${params.sessionId}`,
              sessionId: params.sessionId,
              toolName: "agent_run",
              input: {},
              status: "running",
              createdAt: "2026-09-07",
            },
          ],
          plan: [
            { content: `${params.sessionId} plan`, status: "in_progress" },
          ],
          streamingText: `${params.sessionId} live`,
        };
      default:
        throw new Error(`unexpected method ${method}`);
    }
  });
});

it("creates a task that inherits the latest default instead of freezing the displayed model", async () => {
  const original = fake.call.getMockImplementation()!;
  let projectDefault = { model: "old-kimi", apiProtocol: "auto", reasoningEffort: null } as const as { model: string; apiProtocol: "auto"; reasoningEffort: null };
  fake.call.mockImplementation(async (method, params) => {
    if (method === "workspace.modelGet") return { settings: { model: null, apiProtocol: "auto", reasoningEffort: null }, effective: projectDefault };
    if (method === "session.create") return { id: "new", workspaceId: params.workspaceId };
    if (method === "session.sendMessage") return {};
    if (method === "session.open" && params.sessionId === "new") {
      const snapshot = await original("session.open", { sessionId: "a" });
      return { ...snapshot, session: { ...snapshot.session, id: "new" } };
    }
    return original(method, params);
  });
  const hook = renderHook(useMiniqApp);
  await waitFor(() => expect(hook.result.current.sessionModel.effective?.model).toBe("old-kimi"));
  projectDefault = { model: "gpt-6.1-sol", apiProtocol: "auto", reasoningEffort: null };
  await act(async () => expect(await hook.result.current.actions.startTask("task")).toBe(true));
  expect(fake.call).toHaveBeenCalledWith("session.create", {
    workspaceId: "w",
    approvalMode: "fullAccess",
    modelSettings: { model: null, apiProtocol: "auto", reasoningEffort: null },
  });
});

it.each(["local", "remote"] as const)("keeps %s draft permissions local and resets each new chat", async (mode) => {
  fake.mode = mode;
  const original = fake.call.getMockImplementation()!;
  fake.call.mockImplementation(async (method, params) => {
    if (method === "session.create") return { id: "new", workspaceId: params.workspaceId };
    if (method === "session.sendMessage") return {};
    if (method === "session.open" && params.sessionId === "new") {
      const snapshot = await original("session.open", { sessionId: "a" });
      return { ...snapshot, session: { ...snapshot.session, id: "new" } };
    }
    return original(method, params);
  });
  const hook = renderHook(useMiniqApp);
  await waitFor(() => expect(hook.result.current.sessionModel.ready).toBe(true));
  expect(hook.result.current.connection.approvalMode).toBe("fullAccess");
  act(() => hook.result.current.connection.changeApprovalMode("alwaysAsk"));
  await act(async () => expect(await hook.result.current.actions.startTask("restricted task")).toBe(true));
  expect(fake.call).toHaveBeenCalledWith("session.create", expect.objectContaining({ approvalMode: "alwaysAsk" }));
  expect(fake.call.mock.calls.some(([method]) => method === "settings.update")).toBe(false);
  act(() => hook.result.current.actions.newChat());
  expect(hook.result.current.connection.approvalMode).toBe("fullAccess");
  act(() => hook.result.current.connection.changeApprovalMode("auto"));
  act(() => hook.result.current.actions.selectWorkspace("w"));
  expect(hook.result.current.connection.approvalMode).toBe("fullAccess");
});

it("preserves each existing session while model changes set future conversation defaults", async () => {
  const original = fake.call.getMockImplementation()!;
  const selections = new Map<string, SessionModelSettings>([
    ["a", { model: "gpt", apiProtocol: "responses", reasoningEffort: "high" }],
    ["b", { model: "claude", apiProtocol: "anthropic_messages", reasoningEffort: null }],
  ]);
  let projectDefault: SessionModelSettings = { model: "gemini", apiProtocol: "auto", reasoningEffort: null };
  fake.call.mockImplementation(async (method, params) => {
    if (method === "workspace.modelGet") return { settings: projectDefault, effective: projectDefault };
    if (method === "session.modelGet") return { settings: selections.get(params.sessionId), effective: selections.get(params.sessionId) };
    if (method === "model.update") {
      projectDefault = params.settings;
      if (params.sessionId) selections.set(params.sessionId, params.settings);
      return { settings: params.settings, effective: params.settings };
    }
    if (method === "session.create") {
      selections.set("new", params.modelSettings);
      return { id: "new", workspaceId: params.workspaceId };
    }
    if (method === "session.sendMessage") {
      expect(params.sessionId).toBe("new");
      expect(selections.get("new")).toEqual({ model: "new-model", apiProtocol: "responses", reasoningEffort: "low", subagentModel: "child", subagentReasoningEffort: "medium" });
      return {};
    }
    if (method === "session.open" && params.sessionId === "new") {
      const snapshot = await original("session.open", { sessionId: "a" });
      return { ...snapshot, session: { ...snapshot.session, id: "new" } };
    }
    return original(method, params);
  });
  const hook = renderHook(useMiniqApp);
  await waitFor(() => expect(hook.result.current.catalog.selectedWorkspace?.id).toBe("w"));
  await waitFor(() => expect(hook.result.current.sessionModel.ready).toBe(true));
  expect(hook.result.current.sessionModel.effective?.model).toBe("gemini");
  await act(async () => hook.result.current.sessionModel.update({ model: "new-model", apiProtocol: "responses", reasoningEffort: "low", subagentModel: "child", subagentReasoningEffort: "medium" }));
  await act(async () => expect(await hook.result.current.actions.startTask("test task")).toBe(true));
  expect(fake.call).toHaveBeenCalledWith("session.create", {
    workspaceId: "w",
    approvalMode: "fullAccess",
    modelSettings: { model: "new-model", apiProtocol: "responses", reasoningEffort: "low", subagentModel: "child", subagentReasoningEffort: "medium" },
  });
  for (const [id, expected] of [["a", "gpt"], ["b", "claude"], ["new", "new-model"]]) {
    await act(async () => hook.result.current.actions.openSession(id));
    await waitFor(() => expect(hook.result.current.sessionModel.effective?.model).toBe(expected));
  }
  await act(async () => hook.result.current.actions.openSession("b"));
  await waitFor(() => expect(hook.result.current.sessionModel.ready).toBe(true));
  await act(async () => hook.result.current.sessionModel.update({ model: "gpt-b", apiProtocol: "auto", reasoningEffort: "high" }));
  expect(fake.call).toHaveBeenCalledWith("model.update", {
    sessionId: "b",
    settings: { model: "gpt-b", apiProtocol: "auto", reasoningEffort: "high" },
  });
  await act(async () => hook.result.current.actions.openSession("a"));
  await waitFor(() => expect(hook.result.current.sessionModel.effective?.model).toBe("gpt"));
  act(() => hook.result.current.actions.newChat());
  await waitFor(() => expect(hook.result.current.sessionModel.effective?.model).toBe("gpt-b"));
  expect(fake.call).toHaveBeenCalledWith("model.update", {
    settings: { model: "new-model", apiProtocol: "responses", reasoningEffort: "low", subagentModel: "child", subagentReasoningEffort: "medium" },
  });
});

it("activates a goal before sending the first message of a new session", async () => {
  const original = fake.call.getMockImplementation()!;
  fake.call.mockImplementation(async (method, params) => {
    if (method === "session.create") {
      return {
        id: "goal-session",
        workspaceId: "w",
        workingDirectory: "/workspace",
        title: "goal",
        status: "running",
        createdAt: "2026-09-24",
        updatedAt: "2026-09-24",
      };
    }
    if (method === "session.goal.update" || method === "session.sendMessage") return {};
    if (method === "session.open" && params.sessionId === "goal-session") {
      const snapshot = await original("session.open", { sessionId: "a" });
      return { ...snapshot, session: { ...snapshot.session, id: "goal-session" } };
    }
    return original(method, params);
  });
  const hook = renderHook(useMiniqApp);
  await waitFor(() => expect(hook.result.current.catalog.selectedWorkspace?.id).toBe("w"));
  await waitFor(() => expect(hook.result.current.sessionModel.ready).toBe(true));

  await act(async () => {
    expect(await hook.result.current.actions.startTask("整理项目文档", [], true)).toBe(true);
  });

  const goalCallIndex = fake.call.mock.calls.findIndex(
    ([method]) => method === "session.goal.update",
  );
  const sendCallIndex = fake.call.mock.calls.findIndex(
    ([method]) => method === "session.sendMessage",
  );
  expect(fake.call.mock.calls[goalCallIndex]).toEqual([
    "session.goal.update",
    {
      sessionId: "goal-session",
      goal: "整理项目文档",
      status: "active",
      tokenBudget: null,
    },
  ]);
  expect(goalCallIndex).toBeLessThan(sendCallIndex);
});

it("keeps provider setup opt-in without storing a seen flag", async () => {
  fake.mode = "local";
  fake.providerHasApiKey = false;
  const hook = renderHook(useMiniqApp);

  await waitFor(() => expect(hook.result.current.connection.connectionEpoch).toBe(1));
  expect(hook.result.current.navigation.showSettings).toBe(false);
  expect(localStorage.getItem("miniq.providerOnboarding.v1")).toBeNull();
});

it.each(["local", "remote"] as const)("recovers stale missing-provider state on %s without overlapping or persistent polling", async (mode) => {
  fake.mode = mode;
  fake.providerHasApiKey = false;
  const hook = renderHook(useMiniqApp);
  await waitFor(() => expect(hook.result.current.connection.connectionEpoch).toBe(1));
  await act(async () => hook.result.current.actions.openSession("a"));
  await waitFor(() => expect(hook.result.current.sessionModel.ready).toBe(true));
  expect(getSendBlockedReason(hook.result.current)).toContain("配置模型服务");
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  let finish!: (value: unknown) => void;
  const original = fake.call.getMockImplementation()!;
  fake.call.mockImplementation((method: string, ...args: unknown[]) => method === "settings.get"
    ? new Promise((resolve) => { finish = resolve; })
    : original(method, ...args));
  fake.call.mockClear();
  act(() => {
    window.dispatchEvent(new Event("focus"));
    window.dispatchEvent(new Event("focus"));
    document.dispatchEvent(new Event("visibilitychange"));
  });
  expect(fake.call.mock.calls.filter(([method]) => method === "settings.get")).toHaveLength(1);
  await act(async () => finish({ provider: { hasApiKey: false } }));
  fake.call.mockImplementation(original);
  fake.providerHasApiKey = true;
  await act(async () => { await vi.advanceTimersByTimeAsync(30_000); });
  expect(hook.result.current.connection.providerConfigured).toBe(true);
  expect(getSendBlockedReason(hook.result.current)).toBeUndefined();
  const reads = fake.call.mock.calls.filter(([method]) => method === "settings.get").length;
  await act(async () => {
    await vi.advanceTimersByTimeAsync(90_000);
    window.dispatchEvent(new Event("focus"));
  });
  expect(fake.call.mock.calls.filter(([method]) => method === "settings.get")).toHaveLength(reads);
});

it("blocks unconfigured tasks and follow-ups without opening settings", async () => {
  fake.mode = "local";
  fake.providerHasApiKey = false;
  localStorage.setItem("miniq.providerOnboarding.v1", "seen");
  const hook = renderHook(useMiniqApp);

  await waitFor(() => expect(hook.result.current.connection.connectionEpoch).toBe(1));
  expect(hook.result.current.navigation.showSettings).toBe(false);
  await act(async () => {
    expect(await hook.result.current.actions.startTask("keep this draft")).toBe(false);
  });
  expect(hook.result.current.navigation.showSettings).toBe(false);
  expect(fake.call.mock.calls.some(([method]) => method === "session.create")).toBe(false);
  expect(fake.call.mock.calls.some(([method]) => method === "session.sendMessage")).toBe(false);

  act(() => hook.result.current.navigation.setShowSettings(false));
  await act(async () => { await hook.result.current.actions.openSession("a"); });
  await act(async () => {
    expect(await hook.result.current.actions.sendMessage("keep this follow-up")).toBe(false);
  });
  expect(hook.result.current.navigation.showSettings).toBe(false);
  expect(fake.call.mock.calls.some(([method]) => method === "session.sendMessage")).toBe(false);
});

it("activates a goal before sending its message", async () => {
  const original = fake.call.getMockImplementation()!;
  fake.call.mockImplementation(async (method, params) => {
    if (method === "session.goal.update" || method === "session.sendMessage") return {};
    return original(method, params);
  });
  const hook = renderHook(useMiniqApp);
  await waitFor(() => expect(hook.result.current.connection.connectionEpoch).toBe(1));
  await act(async () => { await hook.result.current.actions.openSession("a"); });

  await act(async () => {
    expect(await hook.result.current.actions.sendMessage("整理发布说明", [], true)).toBe(true);
  });

  expect(fake.call).toHaveBeenCalledWith("session.goal.update", {
    sessionId: "a",
    goal: "整理发布说明",
    status: "active",
    tokenBudget: null,
  });
  expect(fake.call).toHaveBeenCalledWith("session.sendMessage", {
    sessionId: "a",
    message: { role: "user", content: "整理发布说明", attachments: [] },
  });
  const goalCall = fake.call.mock.invocationCallOrder[
    fake.call.mock.calls.findIndex(([method]) => method === "session.goal.update")
  ];
  const sendCall = fake.call.mock.invocationCallOrder[
    fake.call.mock.calls.findIndex(([method]) => method === "session.sendMessage")
  ];
  expect(goalCall).toBeLessThan(sendCall);
});

it("activates a goal before rewriting its message", async () => {
  const original = fake.call.getMockImplementation()!;
  fake.call.mockImplementation(async (method, params) => {
    if (method === "session.goal.update" || method === "session.rewriteMessage") return {};
    return original(method, params);
  });
  const hook = renderHook(useMiniqApp);
  await waitFor(() => expect(hook.result.current.connection.connectionEpoch).toBe(1));
  await act(async () => { await hook.result.current.actions.openSession("a"); });

  await act(async () => {
    expect(await hook.result.current.actions.rewriteMessage(
      "message-1",
      "更新后的目标",
      ["/workspace/brief.md"],
      true,
    )).toBe(true);
  });

  expect(fake.call).toHaveBeenCalledWith("session.goal.update", {
    sessionId: "a",
    goal: "更新后的目标",
    status: "active",
    tokenBudget: null,
  });
  expect(fake.call).toHaveBeenCalledWith("session.rewriteMessage", {
    sessionId: "a",
    messageId: "message-1",
    message: {
      role: "user",
      content: "更新后的目标",
      attachments: ["/workspace/brief.md"],
    },
  });
  const goalCall = fake.call.mock.invocationCallOrder[
    fake.call.mock.calls.findIndex(([method]) => method === "session.goal.update")
  ];
  const rewriteCall = fake.call.mock.invocationCallOrder[
    fake.call.mock.calls.findIndex(([method]) => method === "session.rewriteMessage")
  ];
  expect(goalCall).toBeLessThan(rewriteCall);
});

it("keeps the draft and sends no message when creating its model configuration fails", async () => {
  const original = fake.call.getMockImplementation()!;
  fake.call.mockImplementation((method, params) => {
    if (method === "model.update")
      return Promise.resolve({ settings: params.settings, effective: params.settings });
    if (method === "session.create")
      return Promise.reject(new Error("model configuration rejected"));
    return original(method, params);
  });
  const hook = renderHook(useMiniqApp);
  await waitFor(() => expect(hook.result.current.catalog.selectedWorkspace?.id).toBe("w"));
  await waitFor(() => expect(hook.result.current.sessionModel.ready).toBe(true));
  await act(async () => hook.result.current.sessionModel.update({ ...DEFAULT_MODEL_SETTINGS, model: "draft" }));
  await act(async () => expect(await hook.result.current.actions.startTask("test")).toBe(false));
  expect(hook.result.current.sessionModel.settings.model).toBe("draft");
  expect(hook.result.current.error).toContain("model configuration rejected");
  expect(fake.call.mock.calls.some(([method]) => method === "session.sendMessage")).toBe(false);
});

it("switching failed, running and new sessions isolates state without reconnecting the transport", async () => {
  const hook = renderHook(useMiniqApp);
  await waitFor(() =>
    expect(hook.result.current.connection.connectionEpoch).toBe(1)
  );
  await act(async () => {
    await hook.result.current.actions.openSession("a");
  });
  await waitFor(() =>
    expect(hook.result.current.feed.toolCalls).toHaveLength(1)
  );
  act(() =>
    fake.events.forEach((listener) =>
      listener({ type: "turn_failed", sessionId: "a", error: "A failed" })
    )
  );
  expect(hook.result.current.error).toBe("A failed");
  await act(async () => {
    await hook.result.current.actions.openSession("b");
  });
  expect(hook.result.current.error).toBeNull();
  expect(
    hook.result.current.feed.toolCalls.map((call) => call.sessionId)
  ).toEqual(["b"]);
  act(() => hook.result.current.actions.newChat());
  expect(hook.result.current.error).toBeNull();
  expect(hook.result.current.feed.plan).toEqual([]);
  expect(hook.result.current.feed.toolCalls).toEqual([]);
  expect(fake.connect).toHaveBeenCalledTimes(1);
  expect(
    fake.call.mock.calls.filter(([method]) => method === "session.open")
  ).toHaveLength(2);
  const logged = vi.spyOn(console, "error").mockImplementation(() => {});
  fake.call.mockRejectedValueOnce(new Error("B rename failed"));
  await act(async () => {
    await hook.result.current.actions.renameSession("b", "new name");
  });
  expect(hook.result.current.error).toBeNull();
  await act(async () => {
    await hook.result.current.actions.openSession("b");
  });
  expect(hook.result.current.error).toBe("B rename failed");
  logged.mockRestore();
});

it("loads single-directory desktops during a rolling mobile deployment", async () => {
  const original = fake.call.getMockImplementation()!;
  fake.call.mockImplementation(async (method, params) => {
    const result = await original(method, params);
    if (method === "workspace.list") return { workspaces: result.workspaces.map(({ additionalPaths: _paths, ...workspace }: Record<string, unknown>) => workspace) };
    if (method === "session.list") return { sessions: result.sessions.map(({ workingDirectory: _cwd, ...session }: Record<string, unknown>) => session) };
    return result;
  });
  const hook = renderHook(useMiniqApp);
  await waitFor(() => expect(hook.result.current.connection.connectionEpoch).toBe(1));
  await act(async () => { await hook.result.current.actions.openSession("a"); });
  expect(hook.result.current.catalog.currentWorkspacePaths).toEqual(["/workspace"]);
  expect(hook.result.current.catalog.currentSession?.workingDirectory).toBe("/workspace");
  expect(hook.result.current.catalog.workspaces[0].additionalPaths).toEqual([]);
  expect(hook.result.current.error).toBeNull();
  expect(fake.connect).toHaveBeenCalledTimes(1);
});

it("acknowledges a viewed failure persistently without erasing task evidence or affecting another session", async () => {
  const original = fake.call.getMockImplementation()!;
  let status = "failed";
  fake.call.mockImplementation(async (method, params) => {
    if (method === "session.acknowledgeFailure") {
      expect(params).toEqual({ sessionId: "a", updatedAt: "failure-1" });
      status = "idle";
      return { acknowledged: true };
    }
    const result = await original(method, params);
    if (method === "session.list") {
      return { sessions: result.sessions.map((session: { id: string }) =>
        session.id === "a" ? { ...session, status, updatedAt: "failure-1" } : session) };
    }
    if (method === "session.open" && params.sessionId === "a") {
      return { ...result, canAcknowledgeFailure: true, session: { ...result.session, status, updatedAt: "failure-1" } };
    }
    return result;
  });
  const hook = renderHook(useMiniqApp);
  await waitFor(() => expect(hook.result.current.connection.connectionEpoch).toBe(1));
  await act(async () => { await hook.result.current.actions.openSession("a"); });
  expect(hook.result.current.catalog.currentSession?.status).toBe("idle");
  expect(hook.result.current.catalog.sessions.find((session) => session.id === "b")?.status).toBe("running");
  expect(hook.result.current.feed.plan).toEqual([{ content: "a plan", status: "in_progress" }]);
  expect(hook.result.current.feed.toolCalls).toHaveLength(1);
  await act(async () => {
    await hook.result.current.actions.openSession("b");
    await hook.result.current.actions.openSession("a");
  });
  expect(fake.call.mock.calls.filter(([method]) => method === "session.acknowledgeFailure")).toHaveLength(1);
  expect(fake.connect).toHaveBeenCalledTimes(1);
});

it("does not acknowledge background resyncs, failed loads, or a snapshot superseded by navigation", async () => {
  const original = fake.call.getMockImplementation()!;
  let resolveOpen!: (value: unknown) => void;
  const snapshot = await original("session.open", { sessionId: "a" });
  snapshot.session = { ...snapshot.session, status: "failed", updatedAt: "failure-1" };
  snapshot.canAcknowledgeFailure = true;
  let mode = "resync";
  fake.call.mockImplementation((method, params) => {
    if (method !== "session.open" || params.sessionId !== "a") return original(method, params);
    if (mode === "error") return Promise.reject(new Error("load failed"));
    if (mode === "delayed") return new Promise((resolve) => { resolveOpen = resolve; });
    return Promise.resolve(snapshot);
  });
  const hook = renderHook(useMiniqApp);
  await waitFor(() => expect(hook.result.current.connection.connectionEpoch).toBe(1));
  await act(async () => { await hook.result.current.actions.openSession("a", false); });
  mode = "error";
  await act(async () => { await hook.result.current.actions.openSession("a"); });
  mode = "delayed";
  let opening!: Promise<void>;
  act(() => { opening = hook.result.current.actions.openSession("a"); });
  await act(async () => { await hook.result.current.actions.openSession("b"); });
  await act(async () => { resolveOpen(snapshot); await opening; });
  expect(hook.result.current.catalog.currentSession?.id).toBe("b");
  expect(hook.result.current.feed.streamingText).toBe("b live");
  expect(fake.call.mock.calls.filter(([method]) => method === "session.acknowledgeFailure")).toHaveLength(0);
  expect(fake.connect).toHaveBeenCalledTimes(1);
});

it("opens failures without unsupported requests while the desktop is awaiting its update", async () => {
  const original = fake.call.getMockImplementation()!;
  fake.call.mockImplementation(async (method, params) => {
    const result = await original(method, params);
    return method === "session.open"
      ? { ...result, session: { ...result.session, status: "failed" } }
      : result;
  });
  const hook = renderHook(useMiniqApp);
  await waitFor(() => expect(hook.result.current.connection.connectionEpoch).toBe(1));
  await act(async () => { await hook.result.current.actions.openSession("a"); });
  expect(hook.result.current.error).toBeNull();
  expect(hook.result.current.feed.plan).toHaveLength(1);
  expect(fake.call.mock.calls.some(([method]) => method === "session.acknowledgeFailure")).toBe(false);
});

it("returns question delivery failures to the form and allows another attempt", async () => {
  const original = fake.call.getMockImplementation()!;
  const deliver = vi.fn()
    .mockRejectedValueOnce(new Error("connection interrupted"))
    .mockResolvedValueOnce(undefined);
  fake.call.mockImplementation((method, params) => method === "question.resolve"
    ? deliver(params)
    : original(method, params));
  const hook = renderHook(useMiniqApp);
  await waitFor(() => expect(hook.result.current.connection.connectionEpoch).toBe(1));
  await act(async () => {
    await expect(hook.result.current.actions.resolveQuestion("q", "existing files\n/new/video.mp4"))
      .rejects.toThrow("connection interrupted");
  });
  expect(hook.result.current.error).toBeNull();
  await act(async () => {
    await hook.result.current.actions.resolveQuestion("q", "existing files\n/new/video.mp4");
  });
  expect(deliver).toHaveBeenCalledTimes(2);
  expect(deliver).toHaveBeenLastCalledWith({ questionId: "q", answer: "existing files\n/new/video.mp4" });
  expect(fake.connect).toHaveBeenCalledTimes(1);
});

it.each(["home", "session"])("opens services only on request and preserves the %s draft after settings close", async (page) => {
  fake.mode = "local";
  fake.providerHasApiKey = false;
  let app!: ReturnType<typeof useMiniqApp>;
  function TestApp() {
    app = useMiniqApp();
    return <AppShell app={app} theme="jade" onThemeChange={() => {}} />;
  }
  render(<TestApp />);
  await screen.findByRole("button", { name: "去设置" });
  if (page === "session") {
    await act(async () => app.actions.openSession("a"));
    await waitFor(() => expect(app.catalog.currentSessionId).toBe("a"));
  }
  expect(screen.getByText("保存后返回对话，发送第一条消息验证。草稿会保留。")).toBeTruthy();
  expect(app.navigation.showSettings).toBe(false);
  const input = screen.getByRole("textbox");
  fireEvent.change(input, { target: { value: "保留这份草稿" } });
  fireEvent.click(screen.getByRole("button", { name: "去设置" }));
  expect(app.navigation.settingsTab).toBe("services");
  fireEvent.click(await screen.findByRole("button", { name: "关闭设置" }));
  expect(screen.getByRole("textbox")).toBe(input);
  expect((input as HTMLTextAreaElement).value).toBe("保留这份草稿");
  expect(screen.getByRole("button", { name: "去设置" })).toBeTruthy();
});

it("unmounts the complete session page without orphaned child-task DOM nodes", async () => {
  const logged = vi.spyOn(console, "error").mockImplementation(() => {});
  function TestApp() {
    return (
      <AppShell app={useMiniqApp()} theme="jade" onThemeChange={() => {}} />
    );
  }
  render(<TestApp />);
  await screen.findByRole("button", { name: "a，执行中" });
  fireEvent.click(screen.getByRole("button", { name: "a，执行中" }));
  // The complete session page is lazy-loaded; allow its first import to finish.
  fireEvent.click(await screen.findByRole("button", { name: /子智能体/ }, { timeout: 15000 }));
  expect(await screen.findByText("A child", { selector: "strong" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "b，执行中" }));
  await waitFor(() =>
    expect(screen.queryByRole("region", { name: "子任务" })).toBeNull()
  );
  fireEvent.click(screen.getByRole("button", { name: "a，执行中" }));
  fireEvent.click(await screen.findByRole("button", { name: /子智能体/ }));
  await screen.findByRole("region", { name: "子任务" });
  fireEvent.click(screen.getByRole("button", { name: "新对话" }));
  expect(screen.queryByRole("region", { name: "子任务" })).toBeNull();
  expect(screen.queryByText("A child")).toBeNull();
  expect(
    logged.mock.calls.filter((args) =>
      args.some((arg) => String(arg).includes("same key"))
    )
  ).toEqual([]);
  logged.mockRestore();
});

it("gives the task browser the workbench without a competing review panel", async () => {
  // This test checks panel ownership, not a real iframe navigation.
  const execute = vi.spyOn(embeddedBrowser, "executeEmbeddedBrowserRequest").mockResolvedValue({
    result: { url: "https://example.test/form" },
    capabilities: { navigationControl: true, domSnapshot: true, elementLocators: true, screenshot: false, tabs: true, pointerInput: true, independentPointer: true, keyboardInput: true, selectInput: true },
  });
  fake.mode = "local";
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  const original = fake.call.getMockImplementation()!;
  fake.call.mockImplementation((method, params) => method === "browser.resolve" ? Promise.resolve({}) : method === "session.diff"
    ? Promise.resolve({ files: [{ path: "qa.txt", absolutePath: "/workspace/qa.txt", oldExists: true, newExists: true, binary: false, additions: 1, deletions: 0, hunks: [] }], additions: 1, deletions: 0 })
    : original(method, params));
  let app!: ReturnType<typeof useMiniqApp>;
  function TestApp() {
    app = useMiniqApp();
    return <AppShell app={app} theme="jade" onThemeChange={() => {}} />;
  }
  try {
    render(<TestApp />);
    await screen.findByRole("button", { name: "a，执行中" });
    await act(async () => { await app.actions.openSession("a"); });
    await waitFor(() => expect(app.review.data.files).toHaveLength(1));
    act(() => app.review.setOpen(true));
    expect(await screen.findByRole("complementary", { name: "代码修改审阅" })).toBeTruthy();
    act(() => {
      for (const listener of fake.events) listener({
        type: "browser_driver_requested",
        request: {
          id: "open-task-page", sessionId: "a", browserSessionId: "a",
          operation: "open", arguments: { url: "https://example.test/form" },
        },
      });
    });
    expect(await screen.findByRole("complementary", { name: "网页浏览器" }, { timeout: 10_000 })).toBeTruthy();
    // Drain the browser operation before afterEach resets its RPC mock.
    await waitFor(() => expect(fake.call).toHaveBeenCalledWith(
      "browser.resolve", expect.objectContaining({ requestId: "open-task-page" }),
    ), { timeout: 10_000 });
    expect(screen.queryByRole("complementary", { name: "代码修改审阅" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "关闭浏览器" }));
    expect(await screen.findByRole("complementary", { name: "代码修改审阅" })).toBeTruthy();
  } finally {
    execute.mockRestore();
    cleanup();
    vi.unstubAllGlobals();
  }
});

it("opens desktop observations on remote clients without launching a separate iframe session", async () => {
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  let app!: ReturnType<typeof useMiniqApp>;
  function TestApp() {
    app = useMiniqApp();
    return <AppShell app={app} theme="jade" onThemeChange={() => {}} />;
  }
  try {
    render(<TestApp />);
    await screen.findByRole("button", { name: "a，执行中" }, { timeout: 10_000 });
    await act(async () => { await app.actions.openSession("a"); });
    fireEvent.click(screen.getByRole("button", { name: "更多操作" }));
    fireEvent.click(screen.getByRole("menuitem", { name: "查看桌面网页记录" }));
    await screen.findByRole("complementary", { name: "桌面网页记录" }, { timeout: 10_000 });
    expect(screen.queryByTitle("网页预览")).toBeNull();
    await act(async () => { await app.actions.openSession("b"); });
    expect(screen.queryByRole("complementary", { name: "桌面网页记录" })).toBeNull();
    act(() => window.dispatchEvent(new CustomEvent("miniq:open-browser", { detail: { url: "https://example.test" } })));
    expect(screen.queryByTitle("网页预览")).toBeNull();
  } finally { cleanup(); vi.unstubAllGlobals(); }
}, 20_000);

it("adopts a default-project draft browser before its first task can request that page", async () => {
  fake.mode = "local";
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  const original = fake.call.getMockImplementation()!;
  let resolvedTabs: { result: { tabs: Array<{ tabId: string; url: string }> } } | undefined;
  fake.call.mockImplementation(async (method, params) => {
    if (method === "session.create") return { id: "created", workspaceId: params.workspaceId };
    if (method === "browser.resolve") {
      if (params.requestId === "first-request-tabs") resolvedTabs = params.result;
      return { resolved: true };
    }
    if (method === "session.sendMessage") {
      // The task can issue a browser request before session.open finishes.
      for (const listener of fake.events) listener({
        type: "browser_driver_requested",
        request: { id: "first-request-tabs", sessionId: "created", browserSessionId: "created", operation: "tabs", arguments: {} },
      });
      await waitFor(() => expect(resolvedTabs?.result.tabs).toHaveLength(1));
      return {};
    }
    if (method === "session.open" && params.sessionId === "created") {
      const snapshot = await original("session.open", { sessionId: "a" });
      return { ...snapshot, session: { ...snapshot.session, id: "created" } };
    }
    return original(method, params);
  });
  let app!: ReturnType<typeof useMiniqApp>;
  function TestApp() {
    app = useMiniqApp();
    return <AppShell app={app} theme="jade" onThemeChange={() => {}} />;
  }
  try {
    render(<TestApp />);
    await waitFor(() => expect(app.sessionModel.ready).toBe(true));
    expect(app.catalog.selectedWorkspaceId).toBeNull();
    expect(app.catalog.selectedWorkspace?.id).toBe("w");
    act(() => window.dispatchEvent(new CustomEvent("miniq:open-browser", { detail: { url: "https://form.test/unsaved" } })));
    await screen.findByTitle("网页预览");
    await waitFor(() => expect(screen.getByRole("button", { name: "刷新" }).hasAttribute("disabled")).toBe(false));
    const page = screen.getByTitle("网页预览");
    // Selecting an existing conversation must not adopt unrelated draft pages.
    await act(async () => { await app.actions.openSession("a"); });
    expect(screen.queryByRole("complementary", { name: "网页浏览器" })).toBeNull();
    act(() => app.actions.newChat());
    await waitFor(() => expect(app.sessionModel.ready).toBe(true));
    expect(screen.getByTitle("网页预览")).toBe(page);
    await act(async () => { expect(await app.actions.startTask("请查看已经打开的表单")).toBe(true); });
    expect(resolvedTabs?.result.tabs[0].url).toBe("https://form.test/unsaved");
    expect(app.catalog.currentSessionId).toBe("created");
    expect(screen.getByTitle("网页预览")).toBe(page);
    expect(screen.getByRole("complementary", { name: "网页浏览器" })).toBeTruthy();
    act(() => app.actions.newChat());
    expect(screen.queryByRole("complementary", { name: "网页浏览器" })).toBeNull();
  } finally {
    cleanup();
    vi.unstubAllGlobals();
  }
});

it("reveals observation pages by their exact id without reopening or crossing conversations", async () => {
  fake.mode = "local";
  vi.stubGlobal("ResizeObserver", class { observe() {} disconnect() {} });
  const original = fake.call.getMockImplementation()!;
  const replies = new Map<string, { tabs: Array<{ tabId: string; url: string }> }>();
  fake.call.mockImplementation((method, params) => {
    if (method === "browser.resolve") {
      replies.set(params.requestId, params.result.result);
      return Promise.resolve({ resolved: true });
    }
    return original(method, params);
  });
  let app!: ReturnType<typeof useMiniqApp>;
  let sequence = 0;
  const tabs = async (sessionId: string) => {
    const id = `inspect-tabs-${++sequence}`;
    await act(async () => { for (const listener of fake.events) listener({
      type: "browser_driver_requested", request: { id, sessionId, browserSessionId: sessionId, operation: "tabs", arguments: {} },
    }); });
    await waitFor(() => expect(replies.has(id)).toBe(true));
    return replies.get(id)!.tabs;
  };
  const reveal = (url: string, tabId?: string) => act(() => {
    window.dispatchEvent(new CustomEvent("miniq:open-browser", { detail: { url, tabId } }));
  });
  const activePanel = () => document.querySelector<HTMLElement>(".browser-panel:not(.browser-panel-inactive)")!;
  function TestApp() {
    app = useMiniqApp();
    return <AppShell app={app} theme="jade" onThemeChange={() => {}} />;
  }
  try {
    render(<TestApp />);
    await waitFor(() => expect(app.sessionModel.ready).toBe(true));
    await act(async () => { await app.actions.openSession("a"); });
    reveal("https://form.test/current");
    await screen.findByTitle("网页预览");
    await waitFor(() => expect(within(activePanel()).getByRole("button", { name: "刷新" }).hasAttribute("disabled")).toBe(false));
    const originalPage = activePanel().querySelector("iframe");
    const firstTab = (await tabs("a"))[0];
    fireEvent.click(within(activePanel()).getByRole("button", { name: "关闭浏览器" }));
    reveal("https://form.test/older-observation", firstTab.tabId);
    expect(activePanel().querySelector("iframe")).toBe(originalPage);
    expect(originalPage?.getAttribute("src")).toBe("https://form.test/current");
    expect(await tabs("a")).toHaveLength(1);
    // The same URL is not an identity: manually opening it creates another page.
    reveal("https://form.test/current");
    expect(await tabs("a")).toHaveLength(2);
    reveal("https://form.test/older-observation", firstTab.tabId);
    expect(activePanel().querySelector("iframe")).toBe(originalPage);
    await act(async () => { await app.actions.openSession("b"); });
    reveal("https://form.test/current", firstTab.tabId);
    const otherTab = (await tabs("b"))[0];
    expect(otherTab.tabId).not.toBe(firstTab.tabId);
    expect(activePanel().querySelector("iframe")).not.toBe(originalPage);
    // A closed historical page is recreated at its recorded URL with a new id.
    fireEvent.click(screen.getByRole("button", { name: /^关闭网页标签 / }));
    reveal("https://form.test/history", otherTab.tabId);
    const recreated = (await tabs("b"))[0];
    expect(recreated.tabId).not.toBe(otherTab.tabId);
    expect(recreated.url).toBe("https://form.test/history");
    expect(await tabs("a")).toHaveLength(2);
  } finally {
    cleanup();
    vi.unstubAllGlobals();
  }
});

it("coalesces session refreshes but reloads changes received during an in-flight snapshot", async () => {
  const hook = renderHook(useMiniqApp);
  await waitFor(() =>
    expect(hook.result.current.connection.connectionEpoch).toBe(1)
  );
  let resolveSnapshot!: (value: unknown) => void;
  const original = fake.call.getMockImplementation()!;
  fake.call.mockImplementation((method, params) => {
    if (method !== "session.list") return original(method, params);
    return new Promise((resolve) => {
      resolveSnapshot = resolve;
    });
  });
  let refresh!: Promise<void>;
  act(() => {
    refresh = hook.result.current.catalog.refreshSessions();
  });
  const queued = hook.result.current.catalog.refreshSessions();
  expect(queued).toBe(refresh);
  const updated = {
    id: "new-session",
    title: "new task",
    workspaceId: "w",
    status: "idle",
  };
  fake.call.mockImplementation((method, params) =>
    method === "session.list"
      ? Promise.resolve({ sessions: [updated] })
      : original(method, params)
  );
  await act(async () => {
    resolveSnapshot({ sessions: [] });
    await refresh;
  });
  expect(hook.result.current.catalog.sessions).toEqual([{ ...updated, workingDirectory: "/workspace" }]);
});

it("replays companion navigation before consumer mount and waits for the local catalog", async () => {
  fake.mode = "local";
  const { dispatchCompanionNavigation } = await import("../companionBridge");
  const original = fake.call.getMockImplementation()!;
  let finish!: () => void;
  const catalogGate = new Promise<void>((resolve) => { finish = resolve; });
  fake.call.mockImplementation(async (method, params) => {
    if (method === "workspace.list" || method === "session.list") await catalogGate;
    return original(method, params);
  });
  dispatchCompanionNavigation({ action: "session", workspaceId: "w", sessionId: "b" });
  const hook = renderHook(useMiniqApp);
  await waitFor(() => expect(fake.call).toHaveBeenCalledWith("workspace.list"));
  expect(fake.call.mock.calls.some(([method]) => method === "session.open")).toBe(false);
  await act(async () => finish());
  await waitFor(() => expect(hook.result.current.catalog.currentSessionId).toBe("b"));
  expect(hook.result.current.catalog.currentWorkspace?.id).toBe("w");
  expect(fake.call.mock.calls.filter(([method]) => method === "session.open")).toHaveLength(1);
});

it("rejects remote companion destinations and wrong workspace/session pairing", async () => {
  const { dispatchCompanionNavigation } = await import("../companionBridge");
  const hook = renderHook(useMiniqApp);
  await waitFor(() => expect(hook.result.current.connection.connectionEpoch).toBe(1));
  act(() => { dispatchCompanionNavigation({ action: "session", workspaceId: "w", sessionId: "a" }); });
  await waitFor(() => expect(hook.result.current.error).toContain("不能导航到远程"));
  expect(fake.call.mock.calls.some(([method]) => method === "session.open")).toBe(false);
  fake.mode = "local";
  act(() => { dispatchCompanionNavigation({ action: "session", workspaceId: "other", sessionId: "a" }); });
  await waitFor(() => expect(hook.result.current.error).toContain("不属于该项目"));
  expect(fake.call.mock.calls.some(([method]) => method === "session.open")).toBe(false);
});

it("opens existing services settings and voice composer actions without model/workspace writes", async () => {
  fake.mode = "local";
  const { dispatchCompanionNavigation } = await import("../companionBridge");
  const hook = renderHook(useMiniqApp);
  await waitFor(() => expect(hook.result.current.connection.connectionEpoch).toBe(1));
  act(() => { dispatchCompanionNavigation({ action: "settings" }); });
  await waitFor(() => expect(hook.result.current.navigation.showSettings).toBe(true));
  expect(hook.result.current.navigation.settingsTab).toBe("services");
  act(() => { dispatchCompanionNavigation({ action: "voice", workspaceId: "w", sessionId: "a" }); });
  await waitFor(() => expect(hook.result.current.companionVoiceRequest?.sessionId).toBe("a"));
  expect(hook.result.current.catalog.currentSessionId).toBe("a");
  expect(hook.result.current.navigation.showSettings).toBe(false);
  act(() => { dispatchCompanionNavigation({ action: "voice", workspaceId: "w" }); });
  await waitFor(() => expect(hook.result.current.companionVoiceRequest?.sessionId).toBeNull());
  expect(hook.result.current.catalog.currentSessionId).toBeNull();
  expect(hook.result.current.catalog.selectedWorkspaceId).toBe("w");
  expect(hook.result.current.catalog.currentWorkspace?.id).toBe("w");
  expect(hook.result.current.catalog.currentWorkspacePaths).toEqual(["/workspace"]);
  expect(fake.call.mock.calls.some(([method]) => /Update$|^workspace\.(create|open|updateRoots)|^session\.create$/.test(method))).toBe(false);
});

it("opens and marks a persisted local inbox notice through the real AppShell adapter", async () => {
  fake.mode = "local";
  const { recordAttentionItem, getAttentionItems } = await import("../companionInbox");
  recordAttentionItem({ id: "local-notice", host: null, workspaceId: "w", sessionId: "b", kind: "question", eventKey: "local-question", title: "精确本机会话", detail: "需要确认本地结果" });
  let app!: ReturnType<typeof useMiniqApp>;
  function TestApp() { app = useMiniqApp(); return <AppShell app={app} theme="jade" onThemeChange={() => {}} />; }
  render(<TestApp />);
  await waitFor(() => expect(app.connection.connectionEpoch).toBe(1));
  fireEvent.click(screen.getByRole("button", { name: /^提醒(?:，|$)/ }));
  fireEvent.click(await screen.findByRole("button", { name: /精确本机会话/ }));
  await waitFor(() => expect(app.catalog.currentSessionId).toBe("b"));
  expect(getAttentionItems().items[0].state).toBe("read");
});

it("clears consumed or superseded companion voice focus requests", async () => {
  fake.mode = "local";
  const { dispatchCompanionNavigation } = await import("../companionBridge");
  const hook = renderHook(useMiniqApp);
  await waitFor(() => expect(hook.result.current.connection.connectionEpoch).toBe(1));
  act(() => { dispatchCompanionNavigation({ action: "voice", workspaceId: "w", sessionId: "a" }); });
  await waitFor(() => expect(hook.result.current.companionVoiceRequest?.sessionId).toBe("a"));
  const requestId = hook.result.current.companionVoiceRequest!.id;
  act(() => hook.result.current.actions.companionVoiceHandled(requestId));
  expect(hook.result.current.companionVoiceRequest).toBeUndefined();
  act(() => { dispatchCompanionNavigation({ action: "voice", workspaceId: "w", sessionId: "a" }); });
  await waitFor(() => expect(hook.result.current.companionVoiceRequest?.sessionId).toBe("a"));
  await act(async () => hook.result.current.actions.openSession("b"));
  expect(hook.result.current.companionVoiceRequest).toBeUndefined();
});
