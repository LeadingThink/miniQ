import { Maximize2, Minimize2, RefreshCw, Square } from "lucide-react";
import { useCallback, useEffect, useId, useRef, useState } from "react";
import type { InteractiveChartScope } from "../interactiveChartArtifacts";
import { InteractiveChart } from "./InteractiveChart";
import { Button } from "./ui/Button";
import "./ChartArtifact.css";

type Run = {
  client: InteractiveChartScope["client"];
  status: "loading" | "error";
} | {
  client: InteractiveChartScope["client"];
  status: "ready";
  content: string;
  generation: number;
};

export function ChartArtifact({ scope, artifactId, title }: {
  scope: InteractiveChartScope;
  artifactId: string;
  title: string;
}) {
  const { client, sessionId } = scope;
  const [run, setRun] = useState<Run | null>(null);
  const [expanded, setExpanded] = useState(false);
  const pending = useRef<AbortController | null>(null);
  const generation = useRef(0);
  const panel = useRef<HTMLDialogElement>(null);
  const titleId = useId();
  const current = run?.client === client ? run : null;

  const load = useCallback(async () => {
    pending.current?.abort();
    const request = new AbortController();
    const attempt = ++generation.current;
    pending.current = request;
    setRun({ client, status: "loading" });
    try {
      const result = await client.call<{ content: string }>(
        "session.readChartArtifact", { sessionId, artifactId }, { signal: request.signal },
      );
      if (typeof result?.content !== "string") throw new Error("Invalid chart response");
      if (!request.signal.aborted) setRun({ client, status: "ready", content: result.content, generation: attempt });
    } catch {
      if (!request.signal.aborted) setRun({ client, status: "error" });
    } finally {
      if (pending.current === request) pending.current = null;
    }
  }, [client, sessionId, artifactId]);

  useEffect(() => {
    void load();
    return () => pending.current?.abort();
  }, [load]);

  function toggleExpanded() {
    if (!panel.current) return;
    if (panel.current.open) {
      panel.current.close();
      setExpanded(false);
    } else {
      panel.current.showModal();
      setExpanded(true);
    }
  }

  function stop() {
    pending.current?.abort();
    if (panel.current?.open) panel.current.close();
    setExpanded(false);
    setRun(null);
  }

  return (
    <section className="interactive-chart-artifact" data-chart-artifact={artifactId}>
      <dialog ref={panel} className="interactive-chart-panel" role={expanded ? "dialog" : "group"}
        style={{ display: expanded ? undefined : "block" }}
        aria-labelledby={titleId} onClose={() => setExpanded(false)}>
        <div className="interactive-chart-toolbar">
          <strong id={titleId}>{title}</strong>
          <div className="interactive-chart-actions">
            {(!current || current.status === "error") && (
              <Button size="sm" variant="secondary" onClick={() => void load()}>
                {current ? "重试加载图表" : "加载图表"}
              </Button>
            )}
            {current?.status === "ready" && (
              <Button size="sm" variant="ghost" iconOnly aria-label="重新加载图表"
                icon={<RefreshCw size={15} />} onClick={() => void load()} />
            )}
            {(current?.status === "ready" || expanded) && (
              <Button size="sm" variant="ghost" iconOnly aria-label={expanded ? "收起图表" : "展开图表"}
                aria-expanded={expanded} icon={expanded ? <Minimize2 size={15} /> : <Maximize2 size={15} />}
                onClick={toggleExpanded} />
            )}
            {current && (
              <Button size="sm" variant="ghost" iconOnly aria-label="关闭图表"
                icon={<Square size={14} />} onClick={stop} />
            )}
          </div>
        </div>
        {current?.status === "loading" && <div className="interactive-chart-note" role="status">正在加载图表…</div>}
        {current?.status === "error" && <div className="interactive-chart-note" role="alert">无法读取此图表。</div>}
        {current?.status === "ready" && (
          <InteractiveChart key={current.generation} title={title} source={current.content} />
        )}
      </dialog>
    </section>
  );
}
