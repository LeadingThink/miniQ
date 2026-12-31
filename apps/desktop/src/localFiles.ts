import type { RemotePreviewSource } from "./remoteTransfer";
import { isTauriRuntime } from "./runtime";
import { readRemoteFile, type FileReadOptions } from "./remoteFiles";
import { errorMessage } from "./errorMessage";
import { throwIfAborted } from "./abortSignal";
import { fileTypeInfo } from "./fileTypes";

const NAMED_FILES = /^(?:Dockerfile|Makefile|README|LICENSE|CHANGELOG)(?:\.[A-Za-z0-9]+)?$/i;
const URL_SCHEME = /^[A-Za-z][A-Za-z0-9+.-]*:/;
const WINDOWS_DRIVE = /^[A-Za-z]:[\\/]/;
const FILE_EXTENSIONS = new Set([
  "7z", "aab", "apk", "avi", "bash", "bat", "bmp", "c", "cc", "cjs", "conf",
  "cpp", "cs", "css", "csv", "doc", "docx", "dps", "env", "et", "fish", "gif", "go",
  "gz", "h", "heic", "heif", "hpp", "htm", "html", "ico", "ini", "ipa", "jar", "java",
  "jpeg", "jpg", "jks", "js", "json", "jsonl", "jsx", "keystore", "kt",
  "kts", "less", "lock", "log", "m4a", "m4v", "markdown", "md", "mjs", "mkv", "mov", "mp3",
  "mp4", "pdf", "php", "png", "ppt", "pptx", "ps1", "py", "pyi", "rar",
  "rb", "rs", "rst", "sass", "scss", "sh", "sql", "svelte", "svg", "swift",
  "tar", "tgz", "toml", "ts", "tsv", "tsx", "txt", "vue", "wasm", "wav",
  "webm", "webp", "wps", "xls", "xlsm", "xlsx", "xml", "yaml", "yml", "zsh", "zip",
]);
const TEXT_PREVIEW_EXTENSIONS = new Set([
  "bash", "bat", "c", "cc", "cjs", "conf", "cpp", "cs", "css", "csv",
  "diff", "env", "fish", "go", "h", "hpp", "htm", "html", "ini", "java",
  "js", "json", "jsonl", "jsx", "kt", "kts", "less", "lock", "log",
  "markdown", "md", "mjs", "patch", "php", "ps1", "py", "pyi", "rb", "rs",
  "rst", "sass", "scss", "sh", "sql", "svelte", "svg", "swift", "toml", "ts",
  "tsv", "tsx", "txt", "vue", "xml", "yaml", "yml", "zsh",
]);
const TEXT_PREVIEW_NAMES = new Set([
  ".dockerignore",
  ".editorconfig",
  ".gitattributes",
  ".gitignore",
  ".gitmodules",
  ".npmrc",
  ".prettierignore",
  ".prettierrc",
  "changelog",
  "dockerfile",
  "license",
  "makefile",
  "readme",
]);

export interface LocalFileTarget {
  path: string;
  line: number | null;
  column: number | null;
}

export interface LocalTextFile {
  path: string;
  content: string;
}

export type LocalPreviewKind =
  | "text"
  | "markdown"
  | "image"
  | "audio"
  | "video"
  | "pdf"
  | "docx"
  | "xlsx"
  | "pptx"
  | "officeLegacy"
  | "unsupported";

export interface LocalFilePreview {
  transport?: "storage" | "connection";
  path: string;
  kind: LocalPreviewKind;
  mimeType: string;
  content: string | null;
  dataBase64: string | null;
  /** Full binary documents use a Blob; callers must revoke object URLs. */
  blob?: Blob | null;
  localVideoUrl?: string;
  remoteSource?: RemotePreviewSource;
  textPage?: { end: number; total: number; next?: () => Promise<LocalFilePreview> };
  size: number;
}

export function formatFileSize(bytes: number): string {
  const size = Number.isFinite(bytes) ? Math.max(0, bytes) : 0;
  if (size < 1024) return `${Math.round(size)} B`;
  if (size < 1024 * 1024) return `${(size / 1024).toFixed(size < 10 * 1024 ? 1 : 0)} KB`;
  if (size < 1024 * 1024 * 1024) {
    return `${(size / 1024 / 1024).toFixed(size < 10 * 1024 * 1024 ? 1 : 0)} MB`;
  }
  return `${(size / 1024 / 1024 / 1024).toFixed(size < 10 * 1024 * 1024 * 1024 ? 1 : 0)} GB`;
}

function decodePath(value: string) {
  try {
    return decodeURIComponent(value);
  } catch {
    return value;
  }
}

function normalizeWindowsExtendedPath(value: string): string {
  if (value.startsWith("//?/UNC/")) return `\\\\${value.slice(8).replaceAll("/", "\\")}`;
  if (value.startsWith("\\\\?\\UNC\\")) return `\\\\${value.slice(8)}`;
  if (value.startsWith("//?/")) return value.slice(4);
  if (value.startsWith("\\\\?\\")) return value.slice(4);
  return value;
}

function parseLocation(reference: string): {
  reference: string;
  line: number | null;
  column: number | null;
} {
  const value = reference.trim();
  const patterns = [
    /#L(?<line>\d+)(?:C(?<column>\d+))?$/i,
    /(?<extension>\.[A-Za-z][A-Za-z0-9_-]{0,15}):(?<line>\d+)(?::(?<column>\d+))?$/,
    /\s*\((?:line\s*)?(?<line>\d+)(?:\s*[,，:]\s*(?:column\s*)?(?<column>\d+))?\)$/i,
  ];
  for (const pattern of patterns) {
    const match = pattern.exec(value);
    if (!match?.groups?.line) continue;
    const extension = match.groups.extension ?? "";
    return {
      reference: `${value.slice(0, match.index)}${extension}`.trim(),
      line: Number(match.groups.line),
      column: match.groups.column ? Number(match.groups.column) : null,
    };
  }
  return { reference: value, line: null, column: null };
}

function fileUriPath(reference: string) {
  try {
    const url = new URL(reference);
    let path = decodePath(url.pathname);
    if (/^\/[A-Za-z]:\//.test(path)) path = path.slice(1);
    if (url.host && url.host !== "localhost") {
      return `\\\\${url.host}${path.replaceAll("/", "\\")}`;
    }
    return path;
  } catch {
    return null;
  }
}

export function looksLikeFileReference(reference: string): boolean {
  const value = parseLocation(reference).reference;
  if (!value || /[\r\n<>|*]/.test(value)) return false;
  if (URL_SCHEME.test(value) && !WINDOWS_DRIVE.test(value) && !/^file:/i.test(value)) {
    return false;
  }

  const path = /^file:/i.test(value) ? fileUriPath(value) : decodePath(value);
  if (!path) return false;
  if (path.split(/[\\/]/).some((segment) => segment === "..." || segment === "…")) {
    return false;
  }
  const name = path.split(/[\\/]/).at(-1) ?? "";
  const extension = /\.([A-Za-z0-9_-]+)$/.exec(name)?.[1].toLowerCase();
  return (
    NAMED_FILES.test(name) ||
    (extension !== undefined && FILE_EXTENSIONS.has(extension)) ||
    isTextPreviewFile(path)
  );
}

/**
 * Inline code is usually explanatory text. Only an explicitly rooted path or
 * a path whose relative base is explicit should become an interactive file
 * reference; a snippet such as `logs\\daemon.log` must remain code.
 *
 * Markdown links use `resolveLocalFileReference` directly and remain clickable
 * for ordinary relative destinations such as `docs/README.md`.
 */
export function isExplicitLocalFileReference(reference: string): boolean {
  const value = parseLocation(reference).reference;
  if (!value) return false;
  const path = /^file:/i.test(value) ? fileUriPath(value) : decodePath(value);
  if (!path) return false;
  return (
    WINDOWS_DRIVE.test(path) ||
    path.startsWith("/") ||
    path.startsWith("\\\\") ||
    /^\.\.?[\\/]/.test(path)
  );
}

export function isTextPreviewFile(path: string): boolean {
  const name = path.split(/[\\/]/).at(-1)?.toLowerCase() ?? "";
  if (TEXT_PREVIEW_NAMES.has(name) || /^\.env(?:\..+)?$/.test(name)) return true;
  const extension = /\.([A-Za-z0-9_-]+)$/.exec(name)?.[1].toLowerCase();
  return extension !== undefined && TEXT_PREVIEW_EXTENSIONS.has(extension);
}

export function isMarkdownPreviewFile(path: string): boolean {
  const name = path.split(/[\\/]/).at(-1)?.toLowerCase() ?? "";
  return name === "readme" || name === "changelog" || /\.(?:md|markdown)$/.test(name);
}

export function resolveLocalFileReference(
  reference: string,
  workspacePath?: string | null,
  locationReference?: string | null,
): LocalFileTarget | null {
  if (!looksLikeFileReference(reference)) return null;
  const location = parseLocation(reference);
  const fallbackLocation = locationReference ? parseLocation(locationReference) : null;
  const path = resolveWorkspacePath(location.reference, workspacePath);
  if (!path) return null;
  return {
    path,
    line: location.line ?? fallbackLocation?.line ?? null,
    column: location.column ?? fallbackLocation?.column ?? null,
  };
}

export function resolveWorkspacePath(
  reference: string,
  workspacePath?: string | null,
): string | null {
  const stripped = parseLocation(reference).reference;
  let path = /^file:/i.test(stripped) ? fileUriPath(stripped) : decodePath(stripped);
  if (!path) return null;
  if (/^\/[A-Za-z]:[\\/]/.test(path)) path = path.slice(1);
  path = normalizeWindowsExtendedPath(path);
  if (WINDOWS_DRIVE.test(path) || path.startsWith("/") || path.startsWith("\\\\")) {
    return path;
  }
  if (!workspacePath) return null;

  const separator = workspacePath.includes("\\") ? "\\" : "/";
  path = path.replace(/[\\/]/g, separator).replace(/^\.([\\/])/, "");
  return `${workspacePath.replace(/[\\/]+$/, "")}${separator}${path}`;
}

export async function readLocalTextFile(
  path: string,
  workspacePath?: string | null,
): Promise<LocalTextFile> {
  if (!isTauriRuntime()) throw new Error("文件预览仅在 miniQ 桌面应用中可用");
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<LocalTextFile>("read_local_text_file", { path, workspacePath: workspacePath ?? "" });
}

export async function writeLocalTextFile(
  path: string,
  content: string,
  workspacePath?: string | null,
): Promise<void> {
  if (!isTauriRuntime()) throw new Error("文件编辑仅在 miniQ 桌面应用中可用");
  const { invoke } = await import("@tauri-apps/api/core");
  await invoke("write_local_text_file", {
    path,
    content,
    workspacePath: workspacePath ?? "",
  });
}

export async function readLocalFilePreview(
  path: string,
  workspacePath?: string | null,
  options: FileReadOptions = {},
): Promise<LocalFilePreview> {
  path = normalizeWindowsExtendedPath(path);
  if (!isTauriRuntime() || options.client?.mode === "remote") return readRemoteFile(path, options);
  const { invoke } = await import("@tauri-apps/api/core");
  if (fileTypeInfo(path).type === "video") {
    const { signal } = options;
    if (!signal) throw new Error("视频预览需要可取消的读取请求");
    throwIfAborted(signal);
    const stream = await invoke<{ id: string; url: string; path: string; mimeType: string; size: number }>(
      "open_video_preview", { path, workspacePath: workspacePath ?? "" },
    );
    const close = () => { void invoke("close_video_preview", { id: stream.id }).catch(() => {}); };
    // The panel may have closed while the desktop was creating the stream.
    if (signal.aborted) {
      close();
      throwIfAborted(signal);
    }
    signal.addEventListener("abort", close, { once: true });
    return {
      kind: "video", path: stream.path, mimeType: stream.mimeType, size: stream.size,
      localVideoUrl: stream.url, dataBase64: null, content: null,
    };
  }
  return invoke<LocalFilePreview>("read_local_file_preview", { path, workspacePath: workspacePath ?? "" });
}

/** Only a session-file refusal is grantable; storage/network 403s are not. */
export function canRequestFileAccess(cause: unknown): boolean {
  return errorMessage(cause).startsWith("拒绝打开当前会话未授权的文件:");
}

export interface RemoteFileAccessRequest {
  requestId: string;
  path: string;
}

function remoteFileAccess(options: FileReadOptions) {
  if (options.client?.mode !== "remote" || !options.sessionId) {
    throw new Error("文件授权需要连接桌面并打开当前会话");
  }
  throwIfAborted(options.signal);
  return { client: options.client, sessionId: options.sessionId };
}

export async function requestRemoteFileAccess(path: string, options: FileReadOptions): Promise<RemoteFileAccessRequest> {
  const { client, sessionId } = remoteFileAccess(options);
  const pending = await client.call<RemoteFileAccessRequest>("file.access.request", { sessionId, path }, { signal: options.signal });
  throwIfAborted(options.signal);
  if (typeof pending?.requestId !== "string" || !pending.requestId || typeof pending.path !== "string" || !pending.path) {
    throw new Error("文件授权信息无效，请重新请求");
  }
  return pending;
}

export async function resolveRemoteFileAccess(requestId: string, allow: boolean, options: FileReadOptions): Promise<string | null> {
  const { client, sessionId } = remoteFileAccess(options);
  const result = await client.call<{ allowed: boolean; path?: string }>("file.access.resolve", { sessionId, requestId, allow }, { signal: options.signal });
  throwIfAborted(options.signal);
  if (result?.allowed !== allow || (allow && (typeof result.path !== "string" || !result.path))) {
    throw new Error("文件授权未完成，请重新请求");
  }
  return allow ? result.path! : null;
}

export async function convertOfficePreview(
  path: string,
  workspacePath?: string | null,
): Promise<{ mimeType: string; dataBase64: string }> {
  if (!isTauriRuntime()) throw new Error("旧版 Office/WPS 内嵌预览仅在 Windows 桌面应用中可用");
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke("convert_office_preview", {
    path,
    workspacePath: workspacePath ?? "",
  });
}

/** Upper bound for one pasted file. Mirrors `MAX_PASTED_FILE_BYTES` in `src-tauri/src/local_file.rs`. */
export const MAX_PASTED_FILE_BYTES = 200 * 1024 * 1024;

/** Persists a pasted clipboard file in the app cache and returns its path. */
export async function savePastedFile(file: File): Promise<string> {
  if (!isTauriRuntime()) throw new Error("粘贴文件仅在 miniQ 桌面应用中可用");
  if (file.size === 0) throw new Error("剪贴板文件内容为空");
  if (file.size > MAX_PASTED_FILE_BYTES) {
    throw new Error(`文件不能超过 ${MAX_PASTED_FILE_BYTES / (1024 * 1024)} MB`);
  }

  const dataUrl = await new Promise<string>((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      if (typeof reader.result === "string") resolve(reader.result);
      else reject(new Error("文件读取失败"));
    };
    reader.onerror = () => reject(reader.error ?? new Error("文件读取失败"));
    reader.readAsDataURL(file);
  });
  const separator = dataUrl.indexOf(",");
  if (separator < 0) throw new Error("文件编码失败");
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<string>("save_pasted_file", {
    name: file.name || "pasted-file",
    mimeType: file.type,
    dataBase64: dataUrl.slice(separator + 1),
  });
}

export interface LocalImagePreview {
  remoteSource?: RemotePreviewSource;
  mimeType: string;
  blob?: Blob | null;
  dataBase64: string | null;
}

export async function readImagePreview(path: string, options: FileReadOptions = {}): Promise<LocalImagePreview> {
  if (options.client?.mode === "remote") {
    const file = await readRemoteFile(path, options);
    if (!file.mimeType.startsWith("image/") || (!file.dataBase64 && !file.blob && !file.remoteSource)) throw new Error("远程文件不是可预览的图片");
    return { mimeType: file.mimeType, dataBase64: file.dataBase64, blob: file.blob, remoteSource: file.remoteSource };
  }
  if (!isTauriRuntime()) throw new Error("图片预览仅在 miniQ 桌面应用中可用");
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<LocalImagePreview>("read_image_preview", { path });
}

function browserFileUrl(path: string) {
  const normalized = path.replaceAll("\\", "/");
  return encodeURI(WINDOWS_DRIVE.test(normalized) ? `file:///${normalized}` : `file://${normalized}`);
}

export type LocalPathKind = "file" | "directory";

/** What a path is, so callers can pick preview or the system opener. */
export async function localPathKind(
  path: string,
  workspacePath?: string | null,
): Promise<LocalPathKind> {
  if (!isTauriRuntime()) throw new Error("路径识别仅在 miniQ 桌面应用中可用");
  const { invoke } = await import("@tauri-apps/api/core");
  return invoke<LocalPathKind>("local_path_kind", { path, workspacePath: workspacePath ?? "" });
}

export async function openLocalFile(
  path: string,
  workspacePath?: string | null,
): Promise<void> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("open_local_file", { path, workspacePath: workspacePath ?? "" });
    return;
  }
  window.open(browserFileUrl(path), "_blank", "noopener,noreferrer");
}

export async function revealLocalFile(
  path: string,
  workspacePath?: string | null,
): Promise<void> {
  if (isTauriRuntime()) {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke("reveal_local_file", { path, workspacePath: workspacePath ?? "" });
  }
}

/** Opens the system terminal in a workspace directory (desktop app only). */
export async function openTerminalAt(directory: string): Promise<void> {
  if (!isTauriRuntime()) throw new Error("仅桌面应用可以打开终端");
  const { invoke } = await import("@tauri-apps/api/core");
  await invoke("open_terminal", { directory });
}
