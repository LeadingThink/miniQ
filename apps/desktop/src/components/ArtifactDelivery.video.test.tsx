// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { Artifact } from "../types";
import { ArtifactDelivery } from "./ArtifactDelivery";

const { read } = vi.hoisted(() => ({ read: vi.fn() }));
vi.mock("../localFiles", async (original) => ({
  ...await original<typeof import("../localFiles")>(),
  readLocalFilePreview: read,
}));

const artifact: Artifact = {
  id: "generated-video", sessionId: "s", path: "videos/云海.mp4", kind: "video",
  title: "云海列车视频", createdAt: "2026-12-15T00:00:00Z",
};
const videoFile = { kind: "video", mimeType: "video/mp4", dataBase64: "AA==", content: null };
const props = { artifact, workspacePath: "/work", onOpenFile: vi.fn(), onError: vi.fn() };

beforeEach(() => {
  read.mockReset().mockResolvedValue(videoFile);
  vi.stubGlobal("IntersectionObserver", undefined);
  vi.stubGlobal("URL", class extends URL {
    static createObjectURL = vi.fn(() => "blob:delivered-video");
    static revokeObjectURL = vi.fn();
  });
});
afterEach(() => { cleanup(); vi.clearAllMocks(); vi.unstubAllGlobals(); });

it.each(["mp4", "mov", "webm"])("shows a compact %s thumbnail above the intact deliverable card", async (extension) => {
  render(<ArtifactDelivery {...props} artifact={{ ...artifact, path: `videos/云海.${extension}`, kind: "media" }} />);
  const video = await screen.findByLabelText(artifact.title) as HTMLVideoElement;
  const card = screen.getByRole("region", { name: "交付产物" });
  expect(video.tagName).toBe("VIDEO");
  expect(video.controls).toBe(false);
  expect(video.playsInline).toBe(true);
  expect(video.preload).toBe("metadata");
  expect(video.autoplay).toBe(false);
  expect(video.compareDocumentPosition(card) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "预览" }));
  expect(props.onOpenFile).toHaveBeenCalledWith({ path: `/work/videos/云海.${extension}`, line: null, column: null });
});

it("opens the video for playback and closes without rereading or losing its position", async () => {
  render(<ArtifactDelivery {...props} />);
  const thumbnail = await screen.findByLabelText(artifact.title) as HTMLVideoElement;
  const trigger = screen.getByRole("button", { name: `放大查看 ${artifact.title}` });
  trigger.focus();
  const source = thumbnail.getAttribute("src");
  fireEvent.click(trigger);
  const dialog = screen.getByRole("dialog", { name: artifact.title });
  const player = within(dialog).getByLabelText(artifact.title) as HTMLVideoElement;
  expect(player.controls).toBe(true);
  expect(player.playsInline).toBe(true);
  expect(player.getAttribute("src")).toBe(source);
  expect(document.querySelectorAll("video")).toHaveLength(1);
  Object.defineProperty(player, "duration", { value: 100 });
  fireEvent.loadedMetadata(player);
  player.currentTime = 12;
  fireEvent.timeUpdate(player);
  fireEvent.click(screen.getByRole("button", { name: "关闭视频预览" }));
  expect(screen.queryByRole("dialog")).toBeNull();
  const restored = screen.getByLabelText(artifact.title) as HTMLVideoElement;
  Object.defineProperty(restored, "duration", { value: 100 });
  fireEvent.loadedMetadata(restored);
  expect(restored.currentTime).toBe(12);
  expect(document.activeElement).toBe(screen.getByRole("button", { name: `放大查看 ${artifact.title}` }));
  expect(read).toHaveBeenCalledOnce();
  expect(URL.createObjectURL).toHaveBeenCalledOnce();
  expect(URL.revokeObjectURL).not.toHaveBeenCalled();
});

it("keeps the expanded player open when retrying with the existing data URL source", async () => {
  render(<ArtifactDelivery {...props} />);
  fireEvent.click(await screen.findByRole("button", { name: `放大查看 ${artifact.title}` }));
  const player = within(screen.getByRole("dialog")).getByLabelText(artifact.title);
  fireEvent.error(player);
  expect(screen.getByRole("dialog")).toBeTruthy();
  expect(player.getAttribute("src")).toBe("data:video/mp4;base64,AA==");
  expect(read).toHaveBeenCalledOnce();
  fireEvent.keyDown(screen.getByRole("button", { name: "关闭视频预览" }), { key: "Escape" });
  expect(screen.queryByRole("dialog")).toBeNull();
});

it("keeps file actions after a read failure and retries loading", async () => {
  read.mockRejectedValueOnce(new Error("文件读取失败"));
  render(<ArtifactDelivery {...props} />);
  expect((await screen.findByRole("status")).textContent).toContain("文件读取失败");
  expect(screen.getByRole("region", { name: "交付产物" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "预览" }).hasAttribute("disabled")).toBe(false);
  fireEvent.click(screen.getByRole("button", { name: "重试" }));
  expect(await screen.findByLabelText(artifact.title)).toBeTruthy();
  expect(read).toHaveBeenCalledTimes(2);
});

it("shows a retry after decoding fails and releases the failed source", async () => {
  read.mockResolvedValue({ ...videoFile, blob: new Blob(["video"], { type: "video/mp4" }), dataBase64: null });
  render(<ArtifactDelivery {...props} />);
  fireEvent.error(await screen.findByLabelText(artifact.title));
  expect((await screen.findByRole("status")).textContent).toContain("视频解码失败");
  expect(URL.revokeObjectURL).toHaveBeenCalledWith("blob:delivered-video");
  expect(screen.getByRole("region", { name: "交付产物" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "重试" }));
  expect(await screen.findByLabelText(artifact.title)).toBeTruthy();
  expect(read).toHaveBeenCalledTimes(2);
});

it.each([
  { ...videoFile, kind: "text" },
  { ...videoFile, dataBase64: null },
])("rejects unusable video previews without losing the file card", async (file) => {
  read.mockResolvedValue(file);
  render(<ArtifactDelivery {...props} />);
  expect((await screen.findByRole("status")).textContent).toContain("视频");
  expect(screen.queryByLabelText(artifact.title)).toBeNull();
  expect(screen.getByRole("region", { name: "交付产物" })).toBeTruthy();
});

it("does not load offscreen videos and releases the source on unmount", async () => {
  let intersect!: IntersectionObserverCallback;
  const disconnect = vi.fn();
  vi.stubGlobal("IntersectionObserver", class {
    constructor(callback: IntersectionObserverCallback) { intersect = callback; }
    observe = vi.fn();
    disconnect = disconnect;
  });
  const view = render(<ArtifactDelivery {...props} />);
  expect(read).not.toHaveBeenCalled();
  act(() => intersect([{ isIntersecting: true } as IntersectionObserverEntry], {} as IntersectionObserver));
  await screen.findByLabelText(artifact.title);
  expect(disconnect).toHaveBeenCalled();
  const signal = read.mock.calls[0][2].signal as AbortSignal;
  view.unmount();
  expect(signal.aborted).toBe(true);
  expect(URL.revokeObjectURL).toHaveBeenCalledWith("blob:delivered-video");
});

it("ignores a stale video read after switching deliveries", async () => {
  let finish!: (value: typeof videoFile) => void;
  read.mockReturnValueOnce(new Promise((resolve) => { finish = resolve; }));
  const view = render(<ArtifactDelivery {...props} />);
  await waitFor(() => expect(read).toHaveBeenCalledOnce());
  const signal = read.mock.calls[0][2].signal as AbortSignal;
  view.rerender(<ArtifactDelivery {...props} artifact={{ ...artifact, path: "videos/new.mp4", title: "新视频" }} />);
  await screen.findByLabelText("新视频");
  expect(signal.aborted).toBe(true);
  await act(async () => finish(videoFile));
  expect(URL.createObjectURL).toHaveBeenCalledOnce();
  expect(screen.queryByLabelText(artifact.title)).toBeNull();
});
