import { Database } from "lucide-react";
import { useCallback, useRef, useState } from "react";
import type { ReplyUsageResult } from "../hooks/useReplyUsage";
import { Popover } from "./ui/Popover";
import { TooltipButton } from "./ui/TooltipButton";
import "./ReplyUsageControl.css";

const exact = new Intl.NumberFormat("zh-CN");
const compact = new Intl.NumberFormat("en", { notation: "compact", maximumFractionDigits: 1 });
const formatTokens = (tokens: number | null) => tokens === null ? "未报告" : `${exact.format(tokens)} tok`;

export function ReplyUsageControl({ usage }: { usage: ReplyUsageResult | undefined }) {
  const trigger = useRef<HTMLButtonElement>(null);
  const [open, setOpen] = useState(false);
  const close = useCallback(() => setOpen(false), []);
  const details = usage === "error" ? null : usage;
  const total = details?.totalTokens ?? null;

  return <>
    <TooltipButton title="查看本轮用量" className="reply-usage-trigger" type="button" ref={trigger} aria-haspopup="dialog"
      aria-expanded={open} onClick={() => setOpen((value) => !value)}>
      <Database aria-hidden="true" size={14} />
      <span>用量 {total === null ? usage === undefined ? "…" : "—" : `${compact.format(total)} tok`}</span>
    </TooltipButton>
    <Popover anchorRef={trigger} open={open} onClose={close} label="本轮用量" className="reply-usage-popover" layer="non-modal">
      <div className="reply-usage-heading">
        <Database aria-hidden="true" size={16} />
        <strong>本轮用量</strong>
        {details && <strong className="reply-usage-total">{formatTokens(total)}</strong>}
      </div>
      {details ? <dl className="reply-usage-details">
        {details.models.length > 0 && <><dt>模型</dt><dd>{details.models.join("、")}</dd></>}
        <dt>缓存输入</dt><dd>{formatTokens(details.cachedInputTokens)}</dd>
        <dt>未缓存输入</dt><dd>{formatTokens(details.uncachedInputTokens)}</dd>
        <dt>输出</dt><dd>{formatTokens(details.outputTokens)}</dd>
      </dl> : <p className="reply-usage-status" role="status">
        {usage === undefined ? "正在加载用量…" : usage === "error" ? "暂时无法读取用量" : "这条回复没有可用的用量记录"}
      </p>}
    </Popover>
  </>;
}
