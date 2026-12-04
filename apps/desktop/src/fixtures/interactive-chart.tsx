import { createRoot } from "react-dom/client";
import { Timeline } from "../components/Timeline";
import type { RpcClient } from "../rpc";
import type { Artifact, Message } from "../types";
import "../styles/base.css";
import "../styles/themes.css";
import "../styles/conversation.css";
import "../styles/interactions.css";

const steps = Array.from({ length: 120 }, (_, i) => (i + 1) / 100);
const widget = JSON.stringify({
  parameter: { label: "步长 h", values: steps }, x: [0, 3], y: [0, 7],
  series: [
    { label: "y = x²", points: Array.from({ length: 54 }, (_, i) => [i / 20, (i / 20) ** 2]) },
    { label: "割线 PQ", dashed: true, markers: true, frames: steps.map(h => [[1, 1], [1 + h, (1 + h) ** 2]]) },
    { label: "切线", points: [[0.5, 0], [3, 5]] },
  ],
  readouts: [{ label: "割线斜率", values: steps.map(h => 2 + h) }],
});

const sessionId = "derivative-fixture";
const artifactId = "art_0123456789abcdef0123456789abcdef";
const createdAt = "2026-01-01T00:00:00Z";
const artifact: Artifact = {
  id: artifactId, sessionId, createdAt, kind: "interactive-chart",
  title: "割线如何逼近切线", path: "",
};
const messages: Message[] = [
  { id: "user", sessionId, createdAt, role: "user", content: "画个图解释导数。" },
  { id: "assistant", sessionId, createdAt, role: "assistant", assistantKind: "final",
    content: `拖动步长 h，看割线如何逼近切线。\n\n\`\`\`miniq-chart\n${artifactId}\n\`\`\`` },
];
const client = {
  async call(method: string, params: { sessionId: string; artifactId: string }) {
    if (method === "session.readChartArtifact" && params.sessionId === sessionId && params.artifactId === artifactId) {
      return { content: widget };
    }
    throw new Error("示例仅提供当前会话的导数图表");
  },
} as unknown as RpcClient;
const noop = () => undefined;
const asyncNoop = async () => undefined;

createRoot(document.getElementById("root")!).render(
  <main style={{ height: "100dvh", display: "flex", flexDirection: "column", maxWidth: 920, marginInline: "auto" }}>
    <Timeline client={client} sessionId={sessionId} messages={messages} artifacts={[artifact]}
      toolCalls={[]} approvals={[]} questions={[]} plan={[]} queue={[]} streamingText="" turnProgress={null}
      busy={false} onResolveApproval={noop} onResolveQuestion={noop} onRollback={noop} onOpenFile={noop}
      onOpenUrl={noop} onSteerQueued={asyncNoop} onRemoveQueued={asyncNoop} onUpdateQueued={asyncNoop}
      onRewrite={async () => false} onError={noop} />
  </main>,
);
