import { useEffect, useState } from "react";
import { usePreviewVisibility } from "../hooks/usePreviewVisibility";
import { readLocalFilePreview, type LocalFilePreview } from "../localFiles";
import { useSessionFileAccess } from "../sessionFileAccess";
import { BlobPreview } from "./MediaPreview";
import "./MediaThumbnail.css";

/** Reads within the session scope; remote videos retain signed streaming URLs. */
export function ArtifactVideo({
  path,
  label,
  workspacePath,
}: {
  path: string;
  label: string;
  workspacePath?: string | null;
}) {
  const access = useSessionFileAccess();
  const { ref, visible } = usePreviewVisibility<HTMLDivElement>();
  const [file, setFile] = useState<LocalFilePreview | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);

  useEffect(() => {
    if (!visible) return;
    let cancelled = false;
    const controller = new AbortController();
    setFile(null);
    setError(null);
    void readLocalFilePreview(path, workspacePath, { ...access, signal: controller.signal })
      .then((preview) => {
        if (cancelled) return;
        if (preview.kind !== "video") throw new Error("不是支持的视频格式");
        if (!preview.dataBase64 && !preview.blob && !preview.remoteSource)
          throw new Error("视频内容为空");
        setFile(preview);
      })
      .catch((cause) => {
        if (!cancelled) setError(cause instanceof Error ? cause.message : String(cause));
      });
    return () => {
      cancelled = true;
      controller.abort();
    };
  }, [path, workspacePath, access, visible, attempt]);

  return (
    <div ref={ref} className="media-thumbnail-preview">
      {error ? (
        <div role="status">
          {label || "视频"}：{error}{" "}
          <button type="button" onClick={() => setAttempt((value) => value + 1)}>
            重试
          </button>
        </div>
      ) : file ? (
        <BlobPreview
          expandable
          dataBase64={file.dataBase64 ?? undefined}
          blob={file.blob}
          remoteSource={file.remoteSource}
          mimeType={file.mimeType}
          kind="video"
          label={label}
          onError={setError}
        />
      ) : (
        <div aria-busy="true">正在读取视频…</div>
      )}
    </div>
  );
}
