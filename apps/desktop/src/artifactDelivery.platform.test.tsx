// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { ArtifactDelivery } from "./components/ArtifactDelivery";
import { FilePreviewPanel } from "./components/FilePreviewPanel";
import { useFilePreview } from "./hooks/useFilePreview";
import { Timeline } from "./components/Timeline";
import { readRemoteFile } from "./remoteFiles";
import { SessionFileAccess } from "./sessionFileAccess";
import type { RpcClient } from "./rpc";

const { native } = vi.hoisted(() => ({ native: { enabled: false, invoke: vi.fn() } }));
vi.mock("./runtime", () => ({ isTauriRuntime: () => native.enabled }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: native.invoke }));
vi.mock("./remoteFiles", () => ({ readRemoteFile: vi.fn() }));

beforeEach(() => {
  vi.clearAllMocks();
  const image = { path: "/output/image.png", kind: "image" as const, mimeType: "image/png", dataBase64: "AA==", content: null, size: 1 };
  native.invoke.mockResolvedValue(image);
  vi.mocked(readRemoteFile).mockResolvedValue(image);
  vi.stubGlobal("IntersectionObserver", undefined);
  vi.stubGlobal("URL", class extends URL {
    static createObjectURL = vi.fn(() => "blob:platform-media");
    static revokeObjectURL = vi.fn();
  });
});
afterEach(() => { cleanup(); vi.unstubAllGlobals(); });

const platforms = [
  ["Windows / WebView2", true, false, "D:\\work", "D:\\work\\image.png"],
  ["macOS / WKWebView", true, false, "/Users/me/work", "/Users/me/work/image.png"],
  ["Linux / WebKitGTK", true, false, "/home/me/work", "/home/me/work/image.png"],
  ["desktop remote host", true, true, "/remote/work", "/remote/work/image.png"],
  ["iOS / Capacitor", false, true, "/remote/work", "/remote/work/image.png"],
  ["Android / Capacitor", false, true, "/remote/work", "/remote/work/image.png"],
  ["web remote workbench", false, true, "/remote/work", "/remote/work/image.png"],
] as const;

it.each(platforms)("previews only the final reply image within the session scope on %s", async (_platform, tauri, remote, workspacePath, path) => {
  native.enabled = tauri;
  const client = { mode: remote ? "remote" : "local" } as RpcClient;
  const noop = () => {};
  render(<SessionFileAccess client={client} sessionId="s" workspacePath={workspacePath}>
    <Timeline messages={[
      { id: "user", sessionId: "s", role: "user", content: "画图", createdAt: "2026-12-15T00:00:00Z" },
      { id: "reply", sessionId: "s", role: "assistant", assistantKind: "final", content: "![正文图片](image.png)", createdAt: "2026-12-15T00:00:03Z" },
    ]} artifacts={[
      { id: "draft", sessionId: "s", path: "draft.png", kind: "image", title: "过程图", createdAt: "2026-12-15T00:00:01Z" },
      { id: "final", sessionId: "s", path: "image.png", kind: "image", title: "成品", createdAt: "2026-12-15T00:00:02Z" },
    ]} workspacePath={workspacePath} toolCalls={[]} approvals={[]} questions={[]} plan={[]} queue={[]}
      streamingText="" turnProgress={null} busy={false} onResolveApproval={noop} onResolveQuestion={noop}
      onRollback={noop} onOpenFile={noop} onOpenUrl={noop} onError={noop}
      onSteerQueued={async () => {}} onRemoveQueued={async () => {}} onUpdateQueued={async () => {}} />
  </SessionFileAccess>);
  const thumbnail = await screen.findByRole("button", { name: "放大查看 正文图片" });
  expect(thumbnail.closest(".media-thumbnail-preview")).toBeTruthy();
  expect(screen.getAllByRole("img")).toHaveLength(1);
  expect(screen.getAllByRole("region", { name: "交付产物" })).toHaveLength(2);
  fireEvent.click(thumbnail);
  expect(within(screen.getByRole("dialog", { name: "正文图片" })).getByRole("img").getAttribute("src")).toBe("blob:platform-media");
  if (remote) {
    expect(readRemoteFile).toHaveBeenCalledExactlyOnceWith(path, expect.objectContaining({ client, sessionId: "s", download: true }));
    expect(native.invoke).not.toHaveBeenCalled();
  } else {
    expect(native.invoke).toHaveBeenCalledExactlyOnceWith("read_local_file_preview", { path, workspacePath });
    expect(readRemoteFile).not.toHaveBeenCalled();
  }
});

it.each(platforms)("previews a generated image for a no-workspace session on %s", async (_platform, tauri, remote) => {
  native.enabled = tauri;
  const client = { mode: remote ? "remote" : "local" } as RpcClient;
  const path = remote ? "/remote/output/image.png" : "C:\\output\\image.png";
  render(<SessionFileAccess client={client} sessionId="recent-session" workspacePath="">
    <ArtifactDelivery
      artifact={{ id: "image", sessionId: "recent-session", path, kind: "image", title: "最近生成图片", createdAt: "2026-12-15" }}
      workspacePath=""
      onOpenFile={() => {}}
      onError={() => {}}
    />
  </SessionFileAccess>);

  expect(await screen.findByRole("img", { name: "最近生成图片" })).toBeTruthy();
  if (remote) {
    expect(readRemoteFile).toHaveBeenCalledWith(path, expect.objectContaining({ client, sessionId: "recent-session", download: true }));
  } else {
    expect(native.invoke).toHaveBeenCalledWith("read_local_file_preview", { path, workspacePath: "" });
  }
});

it.each(platforms)("preserves image read permissions and file actions on %s", async (_platform, tauri, remote, workspacePath, path) => {
  // Verify IPC/RPC boundaries; these fixtures do not emulate native engines.
  native.enabled = tauri;
  const client = { mode: remote ? "remote" : "local" } as RpcClient;
  render(<SessionFileAccess client={client} sessionId="s" workspacePath={workspacePath}>
    <ArtifactDelivery artifact={{ id: "image", sessionId: "s", path: "image.png", kind: "media", title: "图片", createdAt: "2026-12-15" }}
      workspacePath={workspacePath} onOpenFile={() => {}} onError={() => {}} />
  </SessionFileAccess>);
  const thumbnail = await screen.findByRole("img", { name: "图片" });
  fireEvent.click(screen.getByRole("button", { name: "放大查看 图片" }));
  const dialog = screen.getByRole("dialog", { name: "图片" });
  expect(within(dialog).getByRole("img").getAttribute("src")).toBe(thumbnail.getAttribute("src"));
  fireEvent.click(screen.getByRole("button", { name: "关闭图片预览" }));
  expect(screen.getByRole("region", { name: "交付产物" })).toBeTruthy();
  const reveal = screen.queryByRole("button", { name: "在文件夹中显示 图片" });
  expect(Boolean(reveal)).toBe(tauri && !remote);
  if (remote) {
    expect(readRemoteFile).toHaveBeenCalledWith(path, expect.objectContaining({ client, sessionId: "s", download: true, signal: expect.any(AbortSignal) }));
    expect(native.invoke).not.toHaveBeenCalled();
  } else {
    expect(native.invoke).toHaveBeenCalledExactlyOnceWith("read_local_file_preview", { path, workspacePath });
    expect(readRemoteFile).not.toHaveBeenCalled();
  }
});

it.each(platforms)("preserves video playback permissions on %s", async (_platform, tauri, remote, workspacePath, imagePath) => {
  native.enabled = tauri;
  const path = imagePath.replace(/image\.png$/, "clip.mp4");
  const client = { mode: remote ? "remote" : "local" } as RpcClient;
  const remoteSource = {
    getUrl: "https://bucket.qiniucs.com/remote-files/r/clip", expiresAt: Date.now() + 60000,
    revision: "v1", size: 1, sha256: "a".repeat(64), transferId: "t", refresh: vi.fn(),
  };
  const url = "http://127.0.0.1:1234/stream/clip.mp4";
  native.invoke.mockImplementation(async command => command === "local_path_kind" ? "file" :
    { path, mimeType: "video/mp4", size: 1, id: "stream", url });
  vi.mocked(readRemoteFile).mockResolvedValue({ path, kind: "video", mimeType: "video/mp4", content: null, size: 1,
    dataBase64: null, remoteSource });
  function Delivery() {
    const preview = useFilePreview(workspacePath, "s", undefined, client);
    return <>
      <ArtifactDelivery artifact={{ id: "video", sessionId: "s", path: "clip.mp4", kind: "video", title: "视频", createdAt: "2026-12-15" }}
        workspacePath={workspacePath} onOpenFile={preview.openFile} onError={() => {}} />
      {preview.state.open && <FilePreviewPanel preview={preview.state} workspacePath={workspacePath} workspacePaths={[]}
        onOpenFile={preview.openFile} onClose={preview.close} onRetry={preview.reopen} onSaveText={preview.saveText} />}
    </>;
  }
  const view = render(<SessionFileAccess client={client} sessionId="s" workspacePath={workspacePath}>
    <Delivery />
  </SessionFileAccess>);
  expect(native.invoke).not.toHaveBeenCalled();
  expect(readRemoteFile).not.toHaveBeenCalled();
  expect(document.querySelector("video")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "预览" }));
  const player = await screen.findByLabelText("clip.mp4", { selector: "video" }) as HTMLVideoElement;
  expect(player.controls).toBe(true);
  expect(player.playsInline).toBe(true);
  expect(player.autoplay).toBe(false);
  expect(screen.getByRole("region", { name: "交付产物" })).toBeTruthy();
  expect(Boolean(screen.queryByRole("button", { name: "打开所在文件夹" }))).toBe(tauri && !remote);
  expect(URL.createObjectURL).not.toHaveBeenCalled();
  if (remote) {
    expect(player.getAttribute("src")).toBe(remoteSource.getUrl);
    expect(readRemoteFile).toHaveBeenCalledWith(path, expect.objectContaining({ client, sessionId: "s", signal: expect.any(AbortSignal) }));
    expect(vi.mocked(readRemoteFile).mock.calls[0][1].download).toBeUndefined();
    expect(native.invoke).not.toHaveBeenCalled();
  } else {
    expect(native.invoke).toHaveBeenCalledWith("open_video_preview", { path, workspacePath });
    expect(readRemoteFile).not.toHaveBeenCalled();
    expect(player.getAttribute("src")).toBe(url);
    view.unmount();
    expect(native.invoke).toHaveBeenCalledWith("close_video_preview", { id: "stream" });
  }
});
