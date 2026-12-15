import type { RemotePreviewSource } from "../remoteTransfer";
import { Maximize, Play, Scan, X, ZoomIn, ZoomOut } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { decodeBase64 } from "../previewBinary";
import { Dialog } from "./ui/Dialog";
import "./MediaPreview.css";
import {
  usePreviewCache,
  usePreviewScroll,
  usePreviewValue,
} from "../previewViewState";

type Props = {
  dataBase64?: string;
  blob?: Blob | null;
  remoteSource?: RemotePreviewSource;
  mimeType: string;
  kind: "image" | "audio" | "video";
  label: string;
  expandable?: boolean;
  onError: (message: string) => void;
};

export function BlobPreview(props: Props) {
  return props.remoteSource ? <RemoteMediaPreview {...props} remoteSource={props.remoteSource} /> : <LocalBlobPreview {...props} />;
}
function RemoteMediaPreview({ remoteSource, ...props }: Props & { remoteSource: RemotePreviewSource }) {
  const [active, setActive] = useState<{ original: RemotePreviewSource; source: RemotePreviewSource }>();
  const source = active?.original === remoteSource ? active.source : remoteSource;
  const renew = useRef<() => void>(() => {});
  const report = useRef(props.onError);
  report.current = props.onError;
  const cache = usePreviewCache();
  useEffect(() => {
    let cancelled = false;
    let attempted = false;
    let pending = false;
    renew.current = () => {
      if (pending || cancelled) return;
      if (attempted) { report.current("媒体预览失败，请重新加载文件"); return; }
      attempted = true;
      pending = true;
      void remoteSource.refresh().then(next => {
        if (!cancelled) setActive({ original: remoteSource, source: next });
      }).catch(cause => { if (!cancelled) report.current(cause instanceof Error ? cause.message : String(cause)); }).finally(() => { pending = false; });
    };
    if (remoteSource.expiresAt <= Date.now()) renew.current();
    else setActive({ original: remoteSource, source: remoteSource });
    return () => { cancelled = true; };
  }, [remoteSource]);
  if (active?.original !== remoteSource && remoteSource.expiresAt <= Date.now()) return <div className="diff-empty">正在刷新预览链接…</div>;
  return props.kind === "image" ? <ImageInspector url={source.getUrl} label={props.label} onError={() => renew.current()} />
    : <TimeMediaInspector url={source.getUrl} {...props} savedCache={cache} onError={() => renew.current()} />;
}

function LocalBlobPreview({ dataBase64, blob, mimeType, ...props }: Props) {
  const onError = useRef(props.onError);
  onError.current = props.onError;
  const [source, setSource] = useState<{
    data: string;
    mime: string;
    url: string;
    fallbackUrl?: string;
  } | null>(null);
  const [useFallback, setUseFallback] = useState(false);
  useEffect(() => {
    let url: string | undefined;
    try {
      const sourceBlob = blob ?? new Blob([decodeBase64(dataBase64 ?? "")], { type: mimeType });
      url = URL.createObjectURL(sourceBlob);
      // Some embedded WebViews (including iOS WKWebView) occasionally fail
      // to hand a blob: URL to the media decoder for remote files. Keep a
      // data URL fallback ready for medium-sized assets on every platform;
      // larger files still use the memory-efficient blob URL only.
      const fallbackUrl = dataBase64 && sourceBlob.size <= 16 * 1024 * 1024
        ? `data:${mimeType};base64,${dataBase64}`
        : undefined;
      setUseFallback(false);
      setSource({ data: blob ? `${sourceBlob.size}:blob` : (dataBase64 ?? ""), mime: mimeType, url, fallbackUrl });
    } catch (error) {
      setSource(null);
      onError.current(error instanceof Error ? error.message : String(error));
    }
    return () => {
      if (url) URL.revokeObjectURL(url);
    };
  }, [blob, dataBase64, mimeType]);
  const sourceKey = blob ? `${blob.size}:blob` : `${dataBase64 ?? ""}`;
  if (!source || source.data !== sourceKey || source.mime !== mimeType) {
    return <div className="diff-empty">正在读取媒体...</div>;
  }
  const sourceUrl = useFallback && source.fallbackUrl ? source.fallbackUrl : source.url;
  const retryWithFallback = () => {
    if (source.fallbackUrl && !useFallback) {
      setUseFallback(true);
      return;
    }
    props.onError(props.kind === "image" ? "图片解码失败" : props.kind === "video" ? "视频解码失败" : "音频解码失败");
  };
  return props.kind === "image" ? (
    <ImageInspector
      key={sourceUrl}
      url={sourceUrl}
      label={props.label}
      onError={retryWithFallback}
    />
  ) : (
    <TimeMediaInspector url={sourceUrl} {...props} onError={retryWithFallback} />
  );
}

export function ImageInspector({
  url,
  label,
  onError,
  intrinsicSize,
}: {
  url: string;
  label: string;
  onError: Props["onError"];
  intrinsicSize?: { width: number; height: number };
}) {
  const [mode, setMode] = usePreviewValue<"fit" | "zoom">("imageMode", "fit");
  const [zoom, setZoom] = usePreviewValue("imageZoom", 100);
  const [dimensions, setDimensions] = useState<{
    width: number;
    height: number;
  } | null>(null);
  const scroll = usePreviewScroll<HTMLDivElement>("image", Boolean(dimensions));
  const updateZoom = (value: number) => {
    setZoom(Math.max(25, Math.min(400, value)));
    setMode("zoom");
  };
  return (
    <div className="media-inspector">
      <div
        className="media-inspector-controls"
        role="group"
        aria-label="图片显示"
      >
        <button
          type="button"
          className="icon-button"
          aria-label="适配图片"
          title="适配图片"
          aria-pressed={mode === "fit"}
          onClick={() => setMode("fit")}
        >
          <Maximize size={16} />
        </button>
        <button
          type="button"
          className="icon-button"
          aria-label="图片原始尺寸"
          title="图片原始尺寸"
          aria-pressed={mode === "zoom" && zoom === 100}
          onClick={() => updateZoom(100)}
        >
          <Scan size={16} />
        </button>
        <button
          type="button"
          className="icon-button"
          aria-label="缩小图片"
          title="缩小图片"
          disabled={!dimensions || (mode === "zoom" && zoom === 25)}
          onClick={() => updateZoom(zoom - 25)}
        >
          <ZoomOut size={16} />
        </button>
        <input
          type="range"
          aria-label="图片缩放比例"
          min={25}
          max={400}
          step={25}
          value={zoom}
          disabled={!dimensions}
          onChange={(event) => updateZoom(Number(event.target.value))}
        />
        <button
          type="button"
          className="icon-button"
          aria-label="放大图片"
          title="放大图片"
          disabled={!dimensions || (mode === "zoom" && zoom === 400)}
          onClick={() => updateZoom(zoom + 25)}
        >
          <ZoomIn size={16} />
        </button>
        <output>{mode === "fit" ? "适配" : `${zoom}%`}</output>
        {dimensions && (
          <span>
            {dimensions.width} × {dimensions.height} px
          </span>
        )}
      </div>
      <div
        {...scroll}
        className={`image-inspector-viewport ${mode}`}
        data-pinch-zoom="true"
        tabIndex={0}
        aria-label="图片画布"
      >
        <img
          src={url}
          referrerPolicy="no-referrer"
          alt={label || "图片预览"}
          style={
            mode === "zoom" && dimensions
              ? {
                  width: (dimensions.width * zoom) / 100,
                  height: (dimensions.height * zoom) / 100,
                }
              : undefined
          }
          onLoad={(event) =>
            setDimensions(
              intrinsicSize ?? {
                width: event.currentTarget.naturalWidth,
                height: event.currentTarget.naturalHeight,
              },
            )
          }
          onError={() => onError("图片解码失败")}
        />
      </div>
    </div>
  );
}

function TimeMediaInspector({
  savedCache,
  url,
  kind,
  label,
  onError,
  expandable,
}: {
  savedCache?: ReturnType<typeof usePreviewCache>;
  url: string;
  kind: Props["kind"];
  label: string;
  onError: Props["onError"];
  expandable?: boolean;
}) {
  const [metadata, setMetadata] = useState("");
  const [expanded, setExpanded] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const wasExpanded = useRef(false);
  useEffect(() => {
    if (wasExpanded.current && !expanded) trigger.current?.focus();
    wasExpanded.current = expanded;
  }, [expanded]);
  const localCache = usePreviewCache();
  const viewCache = savedCache ?? localCache;
  const restoredSource = useRef("");
  const changeExpanded = (value: boolean) => {
    restoredSource.current = "";
    setExpanded(value);
  };
  const elementProps = {
    src: url,
    controls: !expandable || expanded,
    preload: "metadata",
    "aria-label": label || (kind === "video" ? "视频预览" : "音频预览"),
    onLoadedMetadata: (event: React.SyntheticEvent<HTMLMediaElement>) => {
      const media = event.currentTarget;
      const savedTime = viewCache.get("mediaTime");
      if (typeof savedTime === "number" && Number.isFinite(media.duration))
        media.currentTime = Math.min(savedTime, media.duration);
      restoredSource.current = url;
      const duration = Number.isFinite(media.duration)
        ? `${media.duration.toFixed(1)} 秒`
        : "";
      setMetadata(
        media instanceof HTMLVideoElement
          ? `${media.videoWidth} × ${media.videoHeight} px · ${duration}`
          : duration,
      );
    },
    onTimeUpdate: (event: React.SyntheticEvent<HTMLMediaElement>) => {
      if (restoredSource.current === url) viewCache.set("mediaTime", event.currentTarget.currentTime);
    },
    onError: () => onError(kind === "video" ? "视频解码失败" : "音频解码失败"),
  };
  const inspector = (
    <div className="media-inspector">
      {metadata && (!expandable || expanded) && (
        <div className="media-inspector-controls">
          <span>{metadata}</span>
        </div>
      )}
      <div className={`media-preview${expandable && !expanded ? " media-thumbnail" : ""}`}>
        {kind === "video" ? (
          <video {...elementProps} playsInline />
        ) : (
          <audio {...elementProps} />
        )}
        {expandable && !expanded && (
          <button
            ref={trigger}
            type="button"
            className="media-thumbnail-open"
            aria-label={`放大查看 ${label || "视频"}`}
            onClick={() => changeExpanded(true)}
          >
            <Play size={28} aria-hidden="true" />
          </button>
        )}
      </div>
    </div>
  );
  return expanded ? (
    <Dialog open title={label || "视频预览"} className="video-lightbox" onClose={() => changeExpanded(false)}>
      <button
        type="button"
        className="video-lightbox-close icon-button"
        aria-label="关闭视频预览"
        data-autofocus
        onClick={() => changeExpanded(false)}
      >
        <X size={20} />
      </button>
      {inspector}
    </Dialog>
  ) : inspector;
}
