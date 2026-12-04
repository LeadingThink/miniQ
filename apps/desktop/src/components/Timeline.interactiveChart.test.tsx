// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { RpcClient } from "../rpc";
import type { Artifact, Message } from "../types";
import { Md } from "./Md";
import { SharedMarkdown } from "./SharedMarkdown";
import { Timeline, type TimelineProps } from "./Timeline";

afterEach(cleanup);

const at = "2026-01-01T00:00:00Z";
const artifact: Artifact = {
  id: "art_demo", sessionId: "s", kind: "interactive-chart",
  title: "Interactive demo", path: "/workspace/demo.html", createdAt: at,
};
const fence = "```miniq-chart\nart_demo\n```";
const user: Message = { id: "u", sessionId: "s", role: "user", content: "Make a demo", createdAt: at };
const final: Message = { ...user, id: "a", role: "assistant", assistantKind: "final", content: fence };
const noop = () => undefined;
const asyncNoop = async () => undefined;

function timeline(call: ReturnType<typeof vi.fn>, props: Partial<TimelineProps> = {}) {
  return <Timeline
    client={{ call } as unknown as RpcClient} sessionId="s" messages={[user, final]}
    artifacts={[artifact]} toolCalls={[]} approvals={[]} questions={[]} plan={[]} queue={[]}
    streamingText="" turnProgress={null} busy={false} onResolveApproval={noop} onResolveQuestion={noop}
    onRollback={noop} onOpenFile={noop} onOpenUrl={noop} onSteerQueued={asyncNoop}
    onRemoveQueued={asyncNoop} onUpdateQueued={asyncNoop} onRewrite={async () => false} onError={noop}
    {...props}
  />;
}

const runName = "加载图表";
const chart = JSON.stringify({ parameter: {label:"步长", values:[0,1]}, x:[0,2], y:[0,2], series:[{label:"折线", points:[[0,0],[1,1]]}] });
const reloadName = "重新加载图表";
const readCalls = (call: ReturnType<typeof vi.fn>) => call.mock.calls.filter(([method]) => method === "session.readChartArtifact");

it("loads the registered chart only after the final reply settles", async () => {
  const call = vi.fn(async () => ({ content: chart }));
  const client = { call } as unknown as RpcClient;
  const view = render(timeline(call, { client, messages: [user], streamingText: fence, busy: true }));
  expect(screen.queryByRole("button", { name: runName })).toBeNull();
  view.rerender(timeline(call, { client, busy: true }));
  expect(screen.queryByRole("button", { name: runName })).toBeNull();
  view.rerender(timeline(call, { client }));
  const card = view.container.querySelector<HTMLElement>('[data-chart-artifact="art_demo"]')!;
  const source = await within(card).findByRole("img", { name: "Interactive demo" });
  expect(card.querySelector("iframe, img, script, h1")).toBeNull();
  expect(readCalls(call)).toEqual([["session.readChartArtifact", { sessionId: "s", artifactId: "art_demo" }, { signal: expect.any(AbortSignal) }]]);

  const next = { ...user, id: "u2", createdAt: "2026-01-01T00:00:05Z" };
  view.rerender(timeline(call, { client, artifacts: [{ ...artifact }], messages: [user, final, next], streamingText: "new tokens", busy: true }));
  expect(within(card).getByRole("img", { name: "Interactive demo" })).toBe(source);
  expect(readCalls(call)).toHaveLength(1);

  fireEvent.click(within(card).getByRole("button", { name: reloadName }));
  expect(await within(card).findByRole("img", { name: "Interactive demo" })).not.toBe(source);
  expect(readCalls(call)).toHaveLength(2);
  view.unmount();
  render(timeline(call, { client }));
  await screen.findByRole("img", { name: "Interactive demo" });
  expect(readCalls(call)).toHaveLength(3);
});

it.each([
  ["unclosed fence", "```miniq-chart\nart_demo"],
  ["short closing fence", "````miniq-chart\nart_demo\n```"],
  ["different closing delimiter", "```miniq-chart\nart_demo\n~~~"],
  ["fence metadata", "```miniq-chart extra\nart_demo\n```"],
  ["more than one ID", "```miniq-chart\nart_demo\nart_other\n```"],
  ["path", "```miniq-chart\n../art_demo\n```"],
  ["unregistered ID", "```miniq-chart\nart_unknown\n```"],
  ["raw HTML", '<pre><code class="language-miniq-chart">art_demo</code></pre>'],
  ["fence inside another code block", "````markdown\n" + fence + "\n````"],
])("leaves %s inert", (_name, content) => {
  const call = vi.fn();
  render(timeline(call, { messages: [user, { ...final, content }] }));
  expect(screen.queryByRole("button", { name: runName })).toBeNull();
  expect(readCalls(call)).toEqual([]);
});

it("keeps user, tool, interim, interrupted, and standalone Markdown inert", () => {
  const call = vi.fn();
  render(<>
    {timeline(call, { messages: [
      { ...user, content: fence },
      { ...final, id: "tool", role: "tool", assistantKind: undefined },
      { ...final, id: "interim", assistantKind: "interim" },
      { ...final, id: "commentary", assistantKind: "commentary" },
      { ...final, id: "interrupted", assistantKind: "interrupted" },
    ] })}
    <Md>{fence}</Md>
    <SharedMarkdown>{fence}</SharedMarkdown>
  </>);
  expect(screen.queryByRole("button", { name: runName })).toBeNull();
  expect(readCalls(call)).toEqual([]);
});

it.each([
  { sessionId: "other" },
  { kind: "html" },
])("requires the registered artifact's session and kind (%j)", (change) => {
  const call = vi.fn();
  const view = render(timeline(call, { artifacts: [{ ...artifact, ...change }] }));
  expect(screen.queryByRole("button", { name: runName })).toBeNull();
  view.rerender(timeline(call, { sessionId: "other" }));
  expect(screen.queryByRole("button", { name: runName })).toBeNull();
  expect(readCalls(call)).toEqual([]);
});

it("ignores a read that resolves after the selected session changes", async () => {
  let resolve!: (value: { content: string }) => void;
  const call = vi.fn((method: string) => method === "session.readChartArtifact"
    ? new Promise((done) => { resolve = done; }) : Promise.resolve({}));
  const client = { call } as unknown as RpcClient;
  const view = render(timeline(call, { client }));
  const [[, , { signal }]] = readCalls(call);
  view.rerender(timeline(call, { client, sessionId: "other" }));
  expect(signal.aborted).toBe(true);
  await act(async () => resolve({ content: "old session" }));
  expect(screen.queryByRole("img", { name: "Interactive demo" })).toBeNull();
});

it("keeps failed or malformed responses inert and allows an explicit retry and stop", async () => {
  let attempts = 0;
  const call = vi.fn(async (method: string) => {
    if (method !== "session.readChartArtifact") return {};
    if (++attempts === 1) throw new Error("artifact unavailable");
    if (attempts === 2) return { content: { html: "invalid response" } };
    return { content: chart };
  });
  const view = render(timeline(call));
  const card = view.container.querySelector<HTMLElement>('[data-chart-artifact="art_demo"]')!;
  const retry = () => within(card).getByRole("button", { name: "重试加载图表" });
  await within(card).findByRole("alert");
  expect(within(card).queryByRole("img", { name: "Interactive demo" })).toBeNull();
  fireEvent.click(retry());
  await within(card).findByRole("alert");
  expect(within(card).queryByRole("img", { name: "Interactive demo" })).toBeNull();
  fireEvent.click(retry());
  await within(card).findByRole("img", { name: "Interactive demo" });
  fireEvent.click(within(card).getByRole("button", { name: "关闭图表" }));
  expect(within(card).queryByRole("img", { name: "Interactive demo" })).toBeNull();
  expect(within(card).getByRole("button", { name: runName })).toBeTruthy();
});
