// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { RpcClient } from "../rpc";
import { Timeline } from "./Timeline";

vi.mock("./Md", () => ({ Md: ({ children }: { children: string }) => <div>{children}</div> }));
afterEach(cleanup);

function renderReply() {
  const call = vi.fn(async (method: string) => method === "voice.capabilities"
    ? { speak: true, transcribe: false, transcribeModel: null, ttsModel: "tts" }
    : {});
  const noop = () => undefined;
  const asyncNoop = async () => undefined;
  render(<Timeline client={{ call } as unknown as RpcClient} sessionId="s" messages={[
    { id: "u", sessionId: "s", role: "user", content: "问题", createdAt: "2026-12-15T00:00:00Z" },
    { id: "a", sessionId: "s", role: "assistant", assistantKind: "final", content: "回复", createdAt: "2026-12-15T00:00:01Z" },
  ]} toolCalls={[]} approvals={[]} questions={[]} plan={[]} artifacts={[]} queue={[]}
    streamingText="" turnProgress={null} busy={false} onResolveApproval={noop} onResolveQuestion={noop}
    onRollback={noop} onOpenFile={noop} onOpenUrl={noop} onError={noop}
    onSteerQueued={asyncNoop} onRemoveQueued={asyncNoop} onUpdateQueued={asyncNoop}
    onRewrite={async () => true} onFork={async () => true} />);
}

it("shows app-rendered text for every action in the reply footer", async () => {
  renderReply();
  const speak = await screen.findByRole("button", { name: "朗读消息" });
  const footer = speak.closest(".message-footer")!;
  const buttons = Array.from(footer.querySelectorAll("button"));
  const labels = ["复制消息", "第二意见：让另一模型检查", "朗读消息", "重新生成", "创建聊天分支", "查看本轮用量"];
  expect(buttons).toHaveLength(labels.length);
  for (const [index, button] of buttons.entries()) {
    fireEvent.pointerEnter(button.parentElement!);
    expect(screen.getByRole("tooltip").textContent).toBe(labels[index]);
    expect(button.getAttribute("aria-describedby")).toBe(screen.getByRole("tooltip").id);
    expect(button.hasAttribute("title")).toBe(false);
    fireEvent.pointerLeave(button.parentElement!);
    expect(screen.queryByRole("tooltip")).toBeNull();
  }
});
