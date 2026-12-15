import { Check, Copy, LoaderCircle } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { decodeBase64 } from "../previewBinary";
import { readImagePreview } from "../localFiles";
import { useSessionFileAccess } from "../sessionFileAccess";
import { TooltipButton } from "./ui/TooltipButton";

async function canvasPng(blob: Blob): Promise<Blob> {
  if (blob.type === "image/png") return blob;
  const bitmap = await createImageBitmap(blob);
  try {
    const canvas = document.createElement("canvas");
    canvas.width = bitmap.width;
    canvas.height = bitmap.height;
    const context = canvas.getContext("2d");
    if (!context) throw new Error("无法转换图片格式");
    context.drawImage(bitmap, 0, 0);
    return await new Promise<Blob>((resolve, reject) => {
      canvas.toBlob(
        (png) => png ? resolve(png) : reject(new Error("无法转换图片格式")),
        "image/png",
      );
    });
  } finally {
    bitmap.close();
  }
}

export function ImageCopyButton({
  path,
  className = "msg-copy",
  onError,
}: {
  path: string | null;
  className?: string;
  onError?: (message: string) => void;
}) {
  const access = useSessionFileAccess();
  const [state, setState] = useState<"idle" | "copying" | "copied" | "error">("idle");
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined);
  useEffect(() => () => clearTimeout(timer.current), []);
  const status = state === "copied" ? "已复制图片" : state === "error" ? "复制图片失败" : "复制图片";
  const copy = () => {
    if (!navigator.clipboard?.write || typeof ClipboardItem === "undefined") {
      setState("error");
      onError?.("当前环境不支持复制图片");
      return;
    }
    setState("copying");
    if (!path) return;
    const png = readImagePreview(path, { ...access, download: true }).then((preview) => {
      const blob = preview.blob ?? (preview.dataBase64
        ? new Blob([decodeBase64(preview.dataBase64)], { type: preview.mimeType })
        : null);
      if (!blob) throw new Error("无法读取图片内容");
      return canvasPng(blob);
    });
    void navigator.clipboard.write([new ClipboardItem({ "image/png": png })]).then(() => {
      setState("copied");
    }).catch((cause) => {
      setState("error");
      onError?.(`无法复制图片：${cause instanceof Error ? cause.message : String(cause)}`);
    }).finally(() => {
      clearTimeout(timer.current);
      timer.current = setTimeout(() => setState("idle"), 1800);
    });
  };
  return (
    <span className="copy-control">
      <TooltipButton
        type="button"
        className={`${className} ${state}`}
        title={status}
        aria-label={status}
        disabled={!path || state === "copying"}
        onClick={copy}
      >
        {state === "copying" ? <LoaderCircle className="spin" size={14} />
          : state === "copied" ? <Check size={14} /> : <Copy size={14} />}
      </TooltipButton>
      {state === "error" && <small role="alert">复制失败</small>}
    </span>
  );
}
