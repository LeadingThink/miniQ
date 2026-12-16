import { useEffect, useState } from "react";
import { usePreviewVisibility } from "../hooks/usePreviewVisibility";
import { readLocalFilePreview, resolveWorkspacePath } from "../localFiles";
import { decodeBase64 } from "../previewBinary";
import { fileTypeInfo } from "../fileTypes";
import { useSessionFileAccess } from "../sessionFileAccess";
import { ImageLightbox } from "./ImageLightbox";
import "./MediaThumbnail.css";

export function MarkdownImage(props: {
  src?: string;
  alt?: string;
  title?: string;
  expandable?: boolean;
  workspacePath: string;
  workspacePaths: readonly string[];
  referenceBasePath: string;
}) {
  const { src = "", alt = "", title, workspacePath, referenceBasePath } = props;
  const access = useSessionFileAccess();
  const [source, setSource] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  const remote = /^https?:\/\//i.test(src);
  const { ref, visible } = usePreviewVisibility<HTMLSpanElement>(!remote);
  useEffect(() => {
    if (remote || !visible) return;
    let cancelled = false;
    const controller = new AbortController();
    let url: string | undefined;
    setSource(null);
    setError(null);
    const path = src && resolveWorkspacePath(src, referenceBasePath);
    if (path && fileTypeInfo(path).type === "video") {
      setError("请从文件卡片预览视频");
      return;
    }
    if (
      !path ||
      (/^[a-z][a-z\d+.-]*:/i.test(src) && !/^[a-z]:[\\/]/i.test(src))
    ) {
      setError("图片路径无效");
      return;
    }
    // Read the bytes even on remote clients: the Blob renderer needs content,
    // rather than the signed-URL-only response used by media previews.
    void readLocalFilePreview(path, workspacePath, {
      ...access, signal: controller.signal, download: true,
    })
      .then((file) => {
        if (cancelled) return;
        if (file.kind !== "image" && file.mimeType !== "image/svg+xml")
          throw new Error("不是支持的图片格式");
        const data = file.blob ?? (file.dataBase64
          ? decodeBase64(file.dataBase64)
          : file.content);
        if (data === null) throw new Error("图片内容为空");
        url = URL.createObjectURL(new Blob([data], { type: file.mimeType }));
        setSource(url);
      })
      .catch((cause) => {
        if (!cancelled)
          setError(cause instanceof Error ? cause.message : String(cause));
      });
    return () => {
      cancelled = true;
      controller.abort();
      if (url) URL.revokeObjectURL(url);
    };
  }, [src, remote, visible, referenceBasePath, workspacePath, attempt, access]);
  return (
    <span ref={ref} className={`markdown-image${props.expandable ? " media-thumbnail-preview" : ""}`}>
      {error ? (
        <span role="status">
          {alt || "图片"}：{error}{" "}
          <button
            type="button"
            onClick={() => {
              setError(null);
              setAttempt((value) => value + 1);
            }}
          >
            重试
          </button>
        </span>
      ) : remote || source ? (
        <LoadedImage
          key={remote ? src : source!}
          src={remote ? src : source!}
          alt={alt}
          title={title}
          expandable={props.expandable}
          onError={() => setError("图片加载失败")}
        />
      ) : (
        <span aria-busy="true">{alt || "正在读取图片..."}</span>
      )}
    </span>
  );
}

function LoadedImage(props: {
  src: string;
  alt: string;
  title?: string;
  expandable?: boolean;
  onError: () => void;
}) {
  const [open, setOpen] = useState(false);
  const image = (
    <img
      src={props.src}
      alt={props.alt}
      title={props.title}
      loading="lazy"
      decoding="async"
      referrerPolicy="no-referrer"
      onError={props.onError}
    />
  );
  if (!props.expandable) return image;
  return (
    <>
      <button
        type="button"
        className="markdown-image-view"
        aria-label={`放大查看 ${props.alt || "图片"}`}
        onClick={(event) => {
          event.preventDefault();
          event.stopPropagation();
          setOpen(true);
        }}
      >
        {image}
      </button>
      <ImageLightbox open={open} src={props.src} alt={props.alt || "图片"} onClose={() => setOpen(false)} />
    </>
  );
}
