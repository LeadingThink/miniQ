// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { RpcClient } from "../rpc";
import { AgentConversation } from "./AgentConversation";

afterEach(cleanup);

const agent = {
  agentId: "child-1",
  parentId: null,
  name: "实现代理",
  description: "处理前端改动",
  status: "completed",
  model: "model",
  createdAt: "2026-09-07T00:00:00Z",
  queuedMessages: 0,
  error: null,
};

it("loads the child history, keeps the child target, and sends follow-up messages", async () => {
  const call = vi.fn(async (method: string) => {
    if (method === "agent.history") return { revision: 1, entries: [{ index: 0, role: "assistant", textCharacters: 5, toolCount: 0, imageCount: 0 }], nextCursor: null };
    if (method === "agent.message") return { message: { role: "assistant", content: "已完成" } };
    if (method === "agent.sendMessage") return { agentId: "child-1", status: "queued" };
    throw new Error(`unexpected ${method}`);
  });
  render(
    <AgentConversation
      client={{ call, onStatus: () => () => {} } as unknown as RpcClient}
      sessionId="parent"
      parentTitle="主对话"
      agent={agent}
      onBack={vi.fn()}
    />,
  );
  expect(await screen.findByText("已完成")).toBeTruthy();
  fireEvent.change(screen.getByRole("textbox", { name: "发送给 实现代理" }), { target: { value: "继续检查" } });
  fireEvent.click(screen.getByRole("button", { name: "发送给 实现代理" }));
  await waitFor(() => expect(call).toHaveBeenCalledWith("agent.sendMessage", {
    sessionId: "parent",
    agentId: "child-1",
    message: "继续检查",
  }));
  expect(screen.getAllByText("主对话").length).toBeGreaterThan(0);
});
