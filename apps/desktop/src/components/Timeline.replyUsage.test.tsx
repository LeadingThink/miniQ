// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { RpcClient } from "../rpc";
import type { Message } from "../types";

vi.mock("./Md", () => ({ Md: ({ children }: { children: string }) => <div>{children}</div> }));

const { Timeline } = await import("./Timeline");
afterEach(cleanup);

it("shows each saved reply's own usage and preserves the difference between zero and missing cache counts", async () => {
  const messages: Message[] = [
    { id: "u1", role: "user" },
    { id: "a1", role: "assistant", assistantKind: "final" },
    { id: "u2", role: "user" },
    { id: "a2", role: "assistant", assistantKind: "final" },
    { id: "u3", role: "user" },
    { id: "a3", role: "assistant", assistantKind: "commentary" },
  ].map((message, index) => ({
    ...message, sessionId: "s", content: message.id, createdAt: `2026-09-10T00:00:0${index}Z`,
  })) as Message[];
  const call = vi.fn(async (method: string) => method === "session.replyUsage" ? {
    a1: { models: ["model-one"], totalTokens: 5758622, cachedInputTokens: 5383424, uncachedInputTokens: 364226, outputTokens: 10972 },
    a2: { models: ["model-two"], totalTokens: 1020, cachedInputTokens: 0, uncachedInputTokens: null, outputTokens: 20 },
  } : {});
  const noop = () => undefined;
  const asyncNoop = async () => undefined;
  render(<Timeline client={{ call } as unknown as RpcClient} sessionId="s" messages={messages}
    toolCalls={[]} approvals={[]} questions={[]} plan={[]} artifacts={[]} queue={[]}
    streamingText="" turnProgress={null} busy={false} onResolveApproval={noop} onResolveQuestion={noop}
    onRollback={noop} onOpenFile={noop} onOpenUrl={noop} onError={noop}
    onSteerQueued={asyncNoop} onRemoveQueued={asyncNoop} onUpdateQueued={asyncNoop} />);

  const first = await screen.findByRole("button", { name: "用量 5.8M tok" });
  expect(call).toHaveBeenCalledWith("session.replyUsage", { sessionId: "s", replyIds: ["a1", "a2"] }, expect.anything());
  expect(screen.getAllByRole("button", { name: /^用量/ })).toHaveLength(2);
  fireEvent.click(first);
  const panel = screen.getByRole("dialog", { name: "本轮用量" });
  expect(within(panel).getByText("缓存输入").nextElementSibling?.textContent).toBe("5,383,424 tok");
  expect(within(panel).getByText("未缓存输入").nextElementSibling?.textContent).toBe("364,226 tok");
  expect(within(panel).getByText("5,758,622 tok")).toBeTruthy();
  fireEvent.keyDown(panel, { key: "Escape" });
  expect(screen.queryByRole("dialog", { name: "本轮用量" })).toBeNull();
  expect(document.activeElement).toBe(first);

  fireEvent.click(screen.getByRole("button", { name: "用量 1K tok" }));
  const second = within(screen.getByRole("dialog", { name: "本轮用量" }));
  expect(second.getByText("缓存输入").nextElementSibling?.textContent).toBe("0 tok");
  expect(second.getByText("未缓存输入").nextElementSibling?.textContent).toBe("未报告");
});
