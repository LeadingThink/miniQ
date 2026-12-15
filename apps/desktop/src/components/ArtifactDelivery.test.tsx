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
  id: "generated", sessionId: "s", path: "images/鲸鱼.png", kind: "image",
  title: "云海列车", createdAt: "2026-12-15T00:00:00Z",
};
const image = { kind: "image", mimeType: "image/png", dataBase64: "AA==", content: null };
const props = { artifact, workspacePath: "/work", onOpenFile: vi.fn(), onError: vi.fn() };

beforeEach(() => {
  read.mockReset().mockResolvedValue(image);
  vi.stubGlobal("IntersectionObserver", undefined);
  vi.stubGlobal("URL", class extends URL {
    static createObjectURL = vi.fn(() => "blob:delivered-image");
    static revokeObjectURL = vi.fn();
  });
});
afterEach(() => { cleanup(); vi.clearAllMocks(); vi.unstubAllGlobals(); });

it("adds a compact image above the complete deliverable file card", async () => {
  render(<ArtifactDelivery {...props} />);
  const picture = await screen.findByRole("img", { name: artifact.title });
  const card = screen.getByRole("region", { name: "交付产物" });
  expect(picture.getAttribute("src")).toBe("blob:delivered-image");
  expect(picture.getAttribute("loading")).toBe("lazy");
  expect(card.contains(picture)).toBe(false);
  expect(picture.compareDocumentPosition(card) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect(screen.getByText("已就绪")).toBeTruthy();
  expect(screen.getByRole("button", { name: `复制路径 ${artifact.title}` })).toBeTruthy();
  expect(screen.getByRole("button", { name: `更多操作 ${artifact.title}` })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "预览" }));
  expect(props.onOpenFile).toHaveBeenCalledWith({ path: "/work/images/鲸鱼.png", line: null, column: null });
  expect(read).toHaveBeenCalledWith("/work/images/鲸鱼.png", "/work", expect.objectContaining({ download: true }));
});

it("opens the thumbnail in the shared lightbox without reading the file again", async () => {
  render(<ArtifactDelivery {...props} />);
  const picture = await screen.findByRole("img", { name: artifact.title });
  const thumbnail = screen.getByRole("button", { name: `放大查看 ${artifact.title}` });
  thumbnail.focus();
  fireEvent.click(thumbnail);
  const dialog = screen.getByRole("dialog", { name: artifact.title });
  expect(within(dialog).getByRole("img").getAttribute("src")).toBe(picture.getAttribute("src"));
  expect(read).toHaveBeenCalledOnce();
  expect(URL.createObjectURL).toHaveBeenCalledOnce();
  fireEvent.keyDown(screen.getByRole("button", { name: "关闭图片预览" }), { key: "Escape" });
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(document.activeElement).toBe(thumbnail);
  expect(URL.revokeObjectURL).not.toHaveBeenCalled();
});

it("keeps intermediate image cards usable without loading a thumbnail", () => {
  render(<ArtifactDelivery {...props} imagePreview={false} />);
  expect(screen.getByRole("region", { name: "交付产物" })).toBeTruthy();
  expect(screen.queryByRole("img")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "预览" }));
  expect(props.onOpenFile).toHaveBeenCalledWith({ path: "/work/images/鲸鱼.png", line: null, column: null });
  expect(read).not.toHaveBeenCalled();
});

it.each(["pdf", "docx", "zip"])("keeps %s artifacts as file cards without media reads", (extension) => {
  render(<ArtifactDelivery {...props} artifact={{ ...artifact, path: `/work/report.${extension}`, kind: extension }} />);
  expect(screen.getByRole("region", { name: "交付产物" })).toBeTruthy();
  expect(screen.queryByRole("img")).toBeNull();
  expect(read).not.toHaveBeenCalled();
});

it("retains file actions when image loading fails and allows retry", async () => {
  read.mockRejectedValueOnce(new Error("文件读取失败"));
  render(<ArtifactDelivery {...props} />);
  expect(await screen.findByRole("status")).toHaveProperty("textContent", expect.stringContaining("文件读取失败"));
  expect(screen.getByRole("region", { name: "交付产物" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "预览" }).hasAttribute("disabled")).toBe(false);
  fireEvent.click(screen.getByRole("button", { name: "重试" }));
  expect(await screen.findByRole("img", { name: artifact.title })).toBeTruthy();
  expect(read).toHaveBeenCalledTimes(2);
});

it("loads only when the image approaches the viewport", async () => {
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
  await screen.findByRole("img");
  expect(read).toHaveBeenCalledOnce();
  expect(disconnect).toHaveBeenCalled();
  view.unmount();
  expect(URL.revokeObjectURL).toHaveBeenCalledWith("blob:delivered-image");
});

it("ignores a stale read when the displayed artifact changes", async () => {
  let finish!: (value: typeof image) => void;
  read.mockReturnValueOnce(new Promise((resolve) => { finish = resolve; }));
  const view = render(<ArtifactDelivery {...props} />);
  await waitFor(() => expect(read).toHaveBeenCalledOnce());
  const signal = read.mock.calls[0][2].signal as AbortSignal;
  view.rerender(<ArtifactDelivery {...props} artifact={{ ...artifact, path: "/work/new.png", title: "新图片" }} />);
  await screen.findByRole("img", { name: "新图片" });
  expect(signal.aborted).toBe(true);
  await act(async () => finish(image));
  expect(URL.createObjectURL).toHaveBeenCalledOnce();
  expect(screen.getByRole("img").getAttribute("alt")).toBe("新图片");
});
