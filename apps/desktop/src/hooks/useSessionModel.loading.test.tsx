// @vitest-environment jsdom
import { act, cleanup, renderHook } from "@testing-library/react";
import { webcrypto } from "node:crypto";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { HostRpcClient } from "../hostRpc";
import { DEFAULT_MODEL_SETTINGS } from "../modelSelection";
import { RpcClient } from "../rpc";
import { FakeWebSocket, remoteClient } from "../testSupport/rpcSocket";
import { useSessionModel } from "./useSessionModel";

beforeEach(() => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  FakeWebSocket.instances = [];
  vi.stubGlobal("WebSocket", FakeWebSocket);
  vi.stubGlobal("crypto", webcrypto);
});
afterEach(() => {
  cleanup();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const modelResult = (model: string) => ({
  settings: { ...DEFAULT_MODEL_SETTINGS, model },
  effective: { model, apiProtocol: "auto", reasoningEffort: null },
});

async function connection(platform: "desktop" | "ssh" | "remote") {
  if (platform === "remote") {
    const remote = await remoteClient();
    return {
      client: remote.client,
      root: remote.client,
      request: async (index: number) => {
        let request!: Record<string, unknown>;
        await vi.waitFor(async () => {
          const frames = await Promise.all(remote.socket.sent.slice(1).map((_frame, i) => remote.sent(i + 1)));
          request = frames.filter((frame) => typeof frame.method === "string")[index];
          expect(request).toBeDefined();
        });
        return request;
      },
      receive: remote.receive,
      resync: async () => await remote.receive({ type: "remote_resync" }),
    };
  }
  const root = new RpcClient();
  const connected = root.connect({ kind: "local", port: 9000, token: "fixture" });
  const socket = FakeWebSocket.instances[0];
  socket.open();
  await connected;
  return {
    client: platform === "ssh" ? new HostRpcClient(root, "test-host") : root,
    root,
    request: async (index: number) => JSON.parse(socket.sent[index]),
    receive: async (payload: unknown) => socket.receive(payload),
    resync: async () =>
      socket.receive(
        platform === "ssh"
          ? { type: "host_event", hostId: "test-host", event: { type: "remote_resync" } }
          : { type: "remote_resync" },
      ),
  };
}

it.each(["desktop", "ssh", "remote"] as const)(
  "bounds stalled %s model reads without disconnecting the transport and supports retry",
  async (platform) => {
    const transport = await connection(platform);
    const hook = renderHook(() => useSessionModel(transport.client, null, "project"));
    const first = await transport.request(0);
    const modelRequest = platform === "ssh" ? first.params : first;
    expect(modelRequest.method).toBe("workspace.modelGet");
    expect(modelRequest.params).toEqual({ workspaceId: "project" });

    await act(async () => {
      await vi.advanceTimersByTimeAsync(10_000);
    });

    expect(hook.result.current.ready).toBe(false);
    expect(hook.result.current.error).toContain("读取模型配置超时");
    expect(transport.root.connected).toBe(true);
    let retry!: Promise<void>;
    act(() => {
      retry = hook.result.current.reload();
    });
    const second = await transport.request(1);
    await act(async () => {
      await transport.receive({ jsonrpc: "2.0", id: second.id, result: modelResult("current") });
      await retry;
    });
    expect(hook.result.current.ready).toBe(true);
    expect(hook.result.current.error).toBeNull();
    await act(async () => {
      await transport.receive({ jsonrpc: "2.0", id: first.id, result: modelResult("late") });
      await vi.advanceTimersByTimeAsync(60_000);
    });
    expect(hook.result.current.effective?.model).toBe("current");
    expect(transport.root.connected).toBe(true);
    transport.root.disconnect();
  },
);

it.each(["desktop", "ssh", "remote"] as const)("recovers a %s model after resynchronization", async (platform) => {
  const transport = await connection(platform);
  const hook = renderHook(() => useSessionModel(transport.client, "session"));
  const first = await transport.request(0);
  await act(async () => {
    await transport.receive({ jsonrpc: "2.0", id: first.id, error: { code: -32000, message: "read failed" } });
  });
  await vi.waitFor(async () => {
    await act(async () => {});
    expect(hook.result.current.error).toContain("read failed");
  });
  await act(async () => {
    await transport.resync();
  });
  const second = await transport.request(1);
  await act(async () => {
    await transport.receive({ jsonrpc: "2.0", id: second.id, result: modelResult("recovered") });
  });
  await vi.waitFor(async () => {
    await act(async () => {});
    expect(hook.result.current.ready).toBe(true);
  });
  expect(hook.result.current.ready).toBe(true);
  expect(hook.result.current.effective?.model).toBe("recovered");
  expect(hook.result.current.error).toBeNull();
  transport.root.disconnect();
});

it("cancels model reads when switching projects or unmounting", async () => {
  const transport = await connection("desktop");
  const hook = renderHook(({ project }) => useSessionModel(transport.client, null, project), {
    initialProps: { project: "first" },
  });
  hook.rerender({ project: "second" });
  const first = await transport.request(0);
  const second = await transport.request(1);
  await act(async () => {
    await transport.receive({ jsonrpc: "2.0", id: second.id, result: modelResult("second") });
    await vi.advanceTimersByTimeAsync(60_000);
  });
  expect(transport.root.connected).toBe(true);
  expect(hook.result.current.effective?.model).toBe("second");
  await act(async () => {
    await transport.receive({ jsonrpc: "2.0", id: first.id, result: modelResult("first") });
  });
  expect(hook.result.current.effective?.model).toBe("second");
  act(() => {
    void hook.result.current.reload();
  });
  hook.unmount();
  await act(async () => {
    await vi.advanceTimersByTimeAsync(60_000);
  });
  expect(transport.root.connected).toBe(true);
  transport.root.disconnect();
});
