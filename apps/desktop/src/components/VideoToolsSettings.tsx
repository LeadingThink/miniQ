import { CircleAlert, CircleCheck, Film, RefreshCw } from "lucide-react";
import { useEffect, useState } from "react";
import type { RpcClient } from "../rpc";
import "./VideoToolsSettings.css";

type Tool = { state: "ready"; version: string } | { state: "missing" | "unusable" };
type Report = { installing: true } | { installing: false; ffmpeg: Tool; ffprobe: Tool };

function ToolRow({ name, tool }: { name: string; tool: Tool }) {
  const ready = tool.state === "ready";
  const Icon = ready ? CircleCheck : CircleAlert;
  return (
    <div className="settings-toggle-row">
      <span className="settings-row-label">{name}{ready && <small>{tool.version}</small>}</span>
      <span className="video-tool-state" data-state={tool.state}>
        <Icon size={14} aria-hidden="true" />
        {ready ? "已安装" : tool.state === "missing" ? "未安装" : "无法运行"}
      </span>
    </div>
  );
}

export function VideoToolsSettings({ client }: { client: RpcClient }) {
  const [report, setReport] = useState<Report | "checking" | "error">("checking");
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    let timer: number | undefined;
    const check = async () => {
      try {
        const result = await client.call<Report>("media.videoToolsStatus", undefined, { signal, timeoutMs: 8000 });
        if (signal.aborted) return;
        if (!result.installing && (!result.ffmpeg || !result.ffprobe)) {
          setReport("error");
          return;
        }
        setReport(result);
        if (result.installing) timer = window.setTimeout(check, 2500);
      } catch {
        if (!signal.aborted) setReport("error");
      }
    };
    setReport("checking");
    void check();
    return () => {
      controller.abort();
      window.clearTimeout(timer);
    };
  }, [client, attempt]);

  const tools = typeof report === "object" && !report.installing ? report : null;
  const ready = tools?.ffmpeg.state === "ready" && tools.ffprobe.state === "ready";
  const checking = report === "checking";
  const summary = checking ? "正在检测本机的视频处理工具…"
    : report === "error" ? "暂时无法获取安装状态，请重新检测。"
    : !tools ? "正在后台安装，完成后会自动更新。"
    : ready ? "工具已就绪，可以读取视频信息和提取画面。"
    : "两个工具都能正常运行后，才能读取视频信息和提取画面。";
  return (
    <section className="settings-section video-tools" aria-label="视频处理工具">
      <div>
        <div className="settings-section-title">
          <Film size={15} aria-hidden="true" />视频处理工具
          <button type="button" className="secondary" disabled={checking} onClick={() => setAttempt((n) => n + 1)}>
            <RefreshCw size={13} aria-hidden="true" className={checking ? "activity-spinner" : undefined} />重新检测
          </button>
        </div>
        <p role="status" className={report === "error" ? "settings-error" : "settings-section-description"}>{summary}</p>
      </div>
      {tools && <div className="settings-card">
        <ToolRow name="FFmpeg" tool={tools.ffmpeg} />
        <ToolRow name="FFprobe" tool={tools.ffprobe} />
      </div>}
    </section>
  );
}
