// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { Timeline, type TimelineProps } from "./Timeline";
import type { Artifact, Message } from "../types";

const { read } = vi.hoisted(() => ({ read: vi.fn() }));
vi.mock("../localFiles", async (original) => ({
  ...await original<typeof import("../localFiles")>(),
  readLocalFilePreview: read,
}));
beforeEach(() => {
  read.mockReset().mockResolvedValue({ kind: "image", mimeType: "image/png", dataBase64: "AA==", content: null });
  vi.stubGlobal("IntersectionObserver", undefined);
  vi.stubGlobal("URL", class extends URL {
    static createObjectURL = vi.fn(() => "blob:timeline-image");
    static revokeObjectURL = vi.fn();
  });
});
afterEach(() => { cleanup(); vi.unstubAllGlobals(); });

const user: Message = { id: "u", sessionId: "s", role: "user", content: "画一幅画", createdAt: "2026-12-15T00:00:00Z" };
const reply: Message = { id: "a", sessionId: "s", role: "assistant", assistantKind: "final", content: "画好了！[云海列车](images/train.png)", createdAt: "2026-12-15T00:00:02Z" };
const artifact: Artifact = { id: "image", sessionId: "s", path: "/work/images/train.png", kind: "image", title: "云海列车", createdAt: "2026-12-15T00:00:01Z" };
const none: never[] = [];
const noop = () => undefined;
const asyncNoop = async () => undefined;

function timeline(overrides: Partial<TimelineProps> = {}) {
  return <Timeline messages={[user]} artifacts={[artifact]} workspacePath="/work"
    toolCalls={none} approvals={none} questions={none} plan={none} queue={none}
    streamingText="" turnProgress={null} busy={false} onResolveApproval={noop} onResolveQuestion={noop}
    onRollback={noop} onOpenFile={noop} onOpenUrl={noop} onError={noop}
    onSteerQueued={asyncNoop} onRemoveQueued={asyncNoop} onUpdateQueued={asyncNoop}
    {...overrides} />;
}

it("keeps the file card and image-only reply actions alongside the generated image", async () => {
  const onRewrite = vi.fn().mockResolvedValue(true);
  render(timeline({ onRewrite }));
  expect(await screen.findByRole("img", { name: artifact.title })).toBeTruthy();
  expect(screen.getAllByRole("region", { name: "交付产物" })).toHaveLength(1);
  expect(screen.getByRole("button", { name: "复制图片" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "重新生成" }));
  await waitFor(() => expect(onRewrite).toHaveBeenCalledWith(user.id, user.content, undefined));
});

it("adds the same image display for a file linked only in the final reply", async () => {
  render(timeline({ messages: [user, reply], artifacts: none }));
  expect(await screen.findByRole("img", { name: "train.png" })).toBeTruthy();
  expect(screen.getAllByRole("region", { name: "交付产物" })).toHaveLength(1);
  expect(read).toHaveBeenCalledWith(artifact.path, "/work", expect.anything());
});

it.each([false, true])("opens an image embedded in the assistant reply (streaming=%s)", async (streaming) => {
  const content = "已生成 **9:16 竖版海报**。\n\n![上海城市漫游](/work/images/train.png)\n\n完整的后文。";
  render(timeline({ artifacts: none, messages: streaming ? [user] : [user, { ...reply, content }],
    streamingText: streaming ? content : "", busy: streaming }));
  const thumbnail = await screen.findByRole("button", { name: "放大查看 上海城市漫游" });
  expect(thumbnail.closest(".media-thumbnail-preview")).toBeTruthy();
  fireEvent.click(thumbnail);
  expect(within(screen.getByRole("dialog", { name: "上海城市漫游" })).getByRole("img").getAttribute("src")).toBe("blob:timeline-image");
  expect(screen.getByText("完整的后文。")).toBeTruthy();
  expect(read).toHaveBeenCalledOnce();
});

it("does not duplicate deliveries when the registered file is also linked in the reply", async () => {
  render(timeline({ messages: [user, reply] }));
  expect(await screen.findByRole("img", { name: artifact.title })).toBeTruthy();
  expect(screen.getAllByRole("img")).toHaveLength(1);
  expect(screen.getAllByRole("region", { name: "交付产物" })).toHaveLength(1);
  expect(read).toHaveBeenCalledOnce();
});

it("keeps every generated file card but previews only the last image in a turn", async () => {
  const artifacts = Array.from({ length: 6 }, (_, index) => ({
    ...artifact, id: `image-${index}`, path: `/work/${index}.png`, title: `图片 ${index}`,
  }));
  render(timeline({ artifacts }));
  expect(await screen.findByRole("img", { name: "图片 5" })).toBeTruthy();
  expect(screen.getAllByRole("img")).toHaveLength(1);
  expect(screen.getAllByRole("region", { name: "交付产物" })).toHaveLength(6);
  expect(read).toHaveBeenCalledOnce();
  expect(read).toHaveBeenCalledWith("/work/5.png", "/work", expect.anything());
});

it.each([false, true])("previews only the final reply image while keeping intermediate cards (same file=%s)", async (sameFile) => {
  const content = `已生成海报。\n\n![最终海报](${sameFile ? artifact.path : "/work/final.png"})`;
  render(timeline({ messages: [user, { ...reply, content }] }));
  const image = await screen.findByRole("img", { name: "最终海报" });
  expect(screen.getAllByRole("img")).toHaveLength(1);
  expect(screen.getAllByRole("region", { name: "交付产物" })).toHaveLength(1);
  expect(read).toHaveBeenCalledOnce();
  expect(read).toHaveBeenCalledWith(sameFile ? artifact.path : "/work/final.png", "/work", expect.anything());
  fireEvent.click(screen.getByRole("button", { name: "放大查看 最终海报" }));
  expect(within(screen.getByRole("dialog", { name: "最终海报" })).getByRole("img").getAttribute("src")).toBe(image.getAttribute("src"));
});

it("previews only the last image embedded in a reply, retaining the earlier file reference", async () => {
  const onOpenFile = vi.fn();
  render(timeline({ messages: [user, { ...reply, content: "![过程图](/work/draft.png)\n\n![最终图](/work/final.png)" }], artifacts: none, onOpenFile }));
  expect(await screen.findByRole("img", { name: "最终图" })).toBeTruthy();
  expect(screen.getAllByRole("img")).toHaveLength(1);
  fireEvent.click(screen.getByRole("link", { name: "过程图" }));
  expect(onOpenFile).toHaveBeenCalledWith(expect.objectContaining({ path: "/work/draft.png" }));
  expect(read).toHaveBeenCalledOnce();
});

it("selects the final linked image instead of the last registered draft", async () => {
  const draft = { ...artifact, id: "draft", path: "/work/draft.png", title: "过程图", createdAt: "2026-12-15T00:00:01.500Z" };
  render(timeline({ messages: [user, reply], artifacts: [artifact, draft] }));
  expect(await screen.findByRole("img", { name: artifact.title })).toBeTruthy();
  expect(screen.getAllByRole("img")).toHaveLength(1);
  expect(screen.getAllByRole("region", { name: "交付产物" })).toHaveLength(2);
  expect(read).toHaveBeenCalledOnce();
});

it("replaces the current turn's artifact preview when a final image streams", async () => {
  const view = render(timeline({ busy: true }));
  await screen.findByRole("img", { name: artifact.title });
  view.rerender(timeline({ busy: true, streamingText: "![过程图](/work/draft.png)\n\n![最终图](/work/final.png)" }));
  expect(await screen.findByRole("img", { name: "最终图" })).toBeTruthy();
  expect(screen.getAllByRole("img")).toHaveLength(1);
  expect(screen.getByRole("region", { name: "交付产物" })).toBeTruthy();
  expect(read.mock.calls.map(([path]) => path)).toEqual([artifact.path, "/work/final.png"]);
});

it("retains one final preview for each historical turn", async () => {
  const nextUser = { ...user, id: "u2", createdAt: "2026-12-15T00:00:03Z" };
  const nextArtifact = { ...artifact, id: "next", path: "/work/next.png", title: "第二轮", createdAt: "2026-12-15T00:00:04Z" };
  render(timeline({ messages: [user, reply, nextUser], artifacts: [artifact, nextArtifact] }));
  await screen.findByRole("img", { name: "第二轮" });
  expect(screen.getAllByRole("img")).toHaveLength(2);
  expect(screen.getAllByRole("region", { name: "交付产物" })).toHaveLength(2);
});

it("does not reread completed images while the next reply streams", async () => {
  const artifacts = [artifact];
  const view = render(timeline({ messages: [user, reply], artifacts }));
  const picture = await screen.findByRole("img", { name: artifact.title });
  const messages = [user, reply, { ...user, id: "u2", createdAt: "2026-12-15T00:00:03Z" }];
  view.rerender(timeline({ messages, artifacts, busy: true, streamingText: "正在" }));
  view.rerender(timeline({ messages, artifacts, busy: true, streamingText: "正在绘制" }));
  expect(screen.getByRole("img", { name: artifact.title })).toBe(picture);
  expect(read).toHaveBeenCalledOnce();
});


const videoArtifact: Artifact = { ...artifact, id: "video", path: "/work/videos/train.mp4", kind: "video", title: "云海视频" };
const videoReply: Message = { ...reply, content: "生成好了！[云海视频](videos/train.mp4)" };

it.each(["registered", "linked", "both"])("opens %s video deliveries once and retains their file card", async (source) => {
  read.mockResolvedValue({ kind: "video", mimeType: "video/mp4", dataBase64: "AA==", content: null });
  render(timeline({ messages: source === "registered" ? [user] : [user, videoReply], artifacts: source === "linked" ? [] : [videoArtifact] }));
  const title = source === "linked" ? "train.mp4" : videoArtifact.title;
  const thumbnail = await screen.findByLabelText(title) as HTMLVideoElement;
  expect(thumbnail.controls).toBe(false);
  fireEvent.click(screen.getByRole("button", { name: `放大查看 ${title}` }));
  const player = within(screen.getByRole("dialog", { name: title })).getByLabelText(title) as HTMLVideoElement;
  expect(player.tagName).toBe("VIDEO");
  expect(player.controls).toBe(true);
  expect(document.querySelectorAll("video")).toHaveLength(1);
  expect(screen.getAllByRole("region", { name: "交付产物" })).toHaveLength(1);
  expect(read).toHaveBeenCalledOnce();
  expect(read).toHaveBeenCalledWith(videoArtifact.path, "/work", expect.anything());
});

it("preserves the video player and playback position while the next reply streams", async () => {
  read.mockResolvedValue({ kind: "video", mimeType: "video/mp4", dataBase64: "AA==", content: null });
  const artifacts = [videoArtifact];
  const view = render(timeline({ messages: [user, videoReply], artifacts }));
  fireEvent.click(await screen.findByRole("button", { name: `放大查看 ${videoArtifact.title}` }));
  const player = within(screen.getByRole("dialog", { name: videoArtifact.title })).getByLabelText(videoArtifact.title) as HTMLVideoElement;
  player.currentTime = 12;
  const messages = [user, videoReply, { ...user, id: "u2", createdAt: "2026-12-15T00:00:03Z" }];
  view.rerender(timeline({ messages, artifacts, busy: true, streamingText: "正在" }));
  view.rerender(timeline({ messages, artifacts, busy: true, streamingText: "正在生成" }));
  expect(within(screen.getByRole("dialog", { name: videoArtifact.title })).getByLabelText(videoArtifact.title)).toBe(player);
  expect(player.currentTime).toBe(12);
  expect(read).toHaveBeenCalledOnce();
});
