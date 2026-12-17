// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { BlobPreview, ImageInspector } from "./MediaPreview";
import { PreviewViewProvider, PreviewViewStore } from "../previewViewState";
import { Capacitor } from "@capacitor/core";

beforeEach(() => {
  let sequence = 0;
  URL.createObjectURL = vi.fn(() => `blob:media-${++sequence}`);
  URL.revokeObjectURL = vi.fn();
});
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

it("plays the local stream directly and offers system playback on decoder failure", () => {
  const url = "http://127.0.0.1:1234/clip/video";
  const onError = vi.fn();
  render(<BlobPreview localVideoUrl={url} kind="video" mimeType="video/mp4" label="clip" onError={onError} />);
  const video = screen.getByLabelText("clip") as HTMLVideoElement;
  expect(video.src).toBe(url);
  expect(video.controls).toBe(true);
  expect(video.autoplay).toBe(false);
  fireEvent.error(video);
  expect(onError).toHaveBeenCalledWith(expect.stringContaining("系统播放器"));
  expect(URL.createObjectURL).not.toHaveBeenCalled();
});

it("does not recreate media when the parent's error callback changes", () => {
  const view = render(
    <BlobPreview
      dataBase64="AA=="
      mimeType="image/png"
      kind="image"
      label="one"
      onError={() => {}}
    />,
  );
  const image = screen.getByRole("img");
  const onError = vi.fn();
  view.rerender(
    <BlobPreview
      dataBase64="AA=="
      mimeType="image/png"
      kind="image"
      label="one"
      onError={onError}
    />,
  );
  expect(screen.getByRole("img")).toBe(image);
  expect(URL.createObjectURL).toHaveBeenCalledTimes(1);
  fireEvent.error(image);
  fireEvent.error(screen.getByRole("img"));
  expect(onError).toHaveBeenCalledWith("图片解码失败");
});

it("fits images, displays real dimensions and supports native size and zoom", () => {
  render(
    <BlobPreview
      dataBase64="AA=="
      mimeType="image/png"
      kind="image"
      label="chart"
      onError={vi.fn()}
    />,
  );
  const image = screen.getByRole("img");
  Object.defineProperties(image, {
    naturalWidth: { value: 1200 },
    naturalHeight: { value: 800 },
  });
  fireEvent.load(image);
  expect(screen.getByText("1200 × 800 px")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "图片原始尺寸" }));
  expect((image as HTMLImageElement).style.width).toBe("1200px");
  fireEvent.change(screen.getByRole("slider"), { target: { value: 200 } });
  expect((image as HTMLImageElement).style.width).toBe("2400px");
  fireEvent.click(screen.getByRole("button", { name: "适配图片" }));
  expect((image as HTMLImageElement).style.width).toBe("");
});

it("keeps the cursor over the same detail when zooming in and out from a small fit scale", () => {
  vi.stubGlobal("ResizeObserver", class {
    constructor(private callback: (entries: { contentRect: DOMRect }[]) => void) {}
    observe() { this.callback([{ contentRect: new DOMRect(0, 0, 400, 300) }]); }
    disconnect() {}
  });
  render(<ImageInspector url="chart.png" label="chart" onError={vi.fn()}
    intrinsicSize={{ width: 2000, height: 1000 }} />);
  const image = screen.getByRole("img");
  const canvas = screen.getByLabelText("图片画布");
  canvas.getBoundingClientRect = () => new DOMRect(600, 100, 424, 324);
  fireEvent.load(image);
  expect(screen.getByText("20%")).toBeTruthy();
  // The target is 3/4 across the fitted image, 1/4 down, in a side panel.
  const pointer = { clientX: 912, clientY: 212, cancelable: true };
  expect(fireEvent.wheel(canvas, { ...pointer, deltaY: -100 })).toBe(false);
  const width = parseFloat(image.style.width);
  expect(width).toBeGreaterThan(400);
  expect(width).toBeLessThan(500);
  const [dx, dy] = image.style.transform.match(/-?[\d.]+(?=px)/g)!.map(Number);
  expect(812 + dx + width / 4).toBeCloseTo(pointer.clientX);
  expect(262 + dy - parseFloat(image.style.height) / 4).toBeCloseTo(pointer.clientY);
  fireEvent.wheel(canvas, { ...pointer, deltaY: 100 });
  expect(parseFloat(image.style.width)).toBeCloseTo(400);
  expect(fireEvent.wheel(screen.getByRole("slider"), { ...pointer, deltaY: 100 })).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: "适配图片" }));
  fireEvent.wheel(canvas, { ...pointer, clientY: 122, deltaY: -3, deltaMode: 1 });
  expect(image.style.transform).toBe("translate(0px, 0px)");
});

it("restores zoom and pan per file and resets both when returning to fit", () => {
  const store = new PreviewViewStore();
  const preview = (path: string) => (
    <PreviewViewProvider store={store} scope="session" path={path}>
      <ImageInspector url={path} label={path} onError={vi.fn()} intrinsicSize={{ width: 1200, height: 900 }} />
    </PreviewViewProvider>
  );
  const { rerender } = render(preview("a.png"));
  const image = () => screen.getByRole("img");
  fireEvent.load(image());
  fireEvent.change(screen.getByRole("slider"), { target: { value: 200 } });
  fireEvent.keyDown(screen.getByLabelText("图片画布"), { key: "ArrowRight" });
  const position = image().style.transform;
  expect(position).toContain("-40px");
  rerender(preview("b.png"));
  fireEvent.load(image());
  expect(image().style.width).toBe("");
  rerender(preview("a.png"));
  fireEvent.load(image());
  expect(image().style.width).toBe("2400px");
  expect(image().style.transform).toBe(position);
  fireEvent.doubleClick(image());
  expect(image().style.width).toBe("");
  expect(image().style.transform).toBe("");
});

it("releases replaced sources, resets image state and really retries decoding on remount", () => {
  const onError = vi.fn();
  const view = render(
    <BlobPreview
      key={0}
      dataBase64="AA=="
      mimeType="image/png"
      kind="image"
      label="one"
      onError={onError}
    />,
  );
  const first = screen.getByRole("img");
  fireEvent.error(first);
  fireEvent.error(screen.getByRole("img"));
  expect(onError).toHaveBeenCalledWith("图片解码失败");
  view.rerender(
    <BlobPreview
      key={1}
      dataBase64="AA=="
      mimeType="image/png"
      kind="image"
      label="one"
      onError={onError}
    />,
  );
  expect(screen.getByRole("img")).not.toBe(first);
  expect(URL.revokeObjectURL).toHaveBeenCalledWith("blob:media-1");
  view.rerender(
    <BlobPreview
      key={1}
      dataBase64="AQ=="
      mimeType="image/png"
      kind="image"
      label="two"
      onError={onError}
    />,
  );
  expect(screen.getByRole("img").getAttribute("src")).toBe("blob:media-3");
  view.unmount();
  expect(URL.revokeObjectURL).toHaveBeenCalledTimes(3);
});

it("reports malformed base64 without crashing the preview tree", () => {
  const onError = vi.fn();
  render(
    <BlobPreview
      dataBase64="invalid!"
      mimeType="image/png"
      kind="image"
      label="bad"
      onError={onError}
    />,
  );
  expect(onError).toHaveBeenCalled();
  expect(URL.createObjectURL).not.toHaveBeenCalled();
});

it("uses an inline, metadata-only video player and reports decode errors", () => {
  const onError = vi.fn();
  render(
    <BlobPreview
      dataBase64="AA=="
      mimeType="video/mp4"
      kind="video"
      label="clip"
      onError={onError}
    />,
  );
  const video = screen.getByLabelText("clip") as HTMLVideoElement;
  expect(video.preload).toBe("metadata");
  expect(video.playsInline).toBe(true);
  expect(video.autoplay).toBe(false);
  fireEvent.error(video);
  fireEvent.error(screen.getByLabelText("clip"));
  expect(onError).toHaveBeenCalledWith("视频解码失败");
});

it("falls back to a data URL when Android WebView cannot decode a blob URL", () => {
  const platform = vi.spyOn(Capacitor, "getPlatform").mockReturnValue("android");
  const onError = vi.fn();
  render(
    <BlobPreview
      dataBase64="AQID"
      mimeType="video/mp4"
      kind="video"
      label="mobile clip"
      onError={onError}
    />,
  );
  const video = screen.getByLabelText("mobile clip") as HTMLVideoElement;
  expect(video.src).toContain("blob:media-");
  fireEvent.error(video);
  const fallback = screen.getByLabelText("mobile clip") as HTMLVideoElement;
  expect(fallback.src).toBe("data:video/mp4;base64,AQID");
  fireEvent.error(fallback);
  expect(onError).toHaveBeenCalledWith("视频解码失败");
  platform.mockRestore();
});

it("falls back to a data URL when a browser or iOS WebView cannot decode a blob URL", () => {
  const platform = vi.spyOn(Capacitor, "getPlatform").mockReturnValue("ios");
  const onError = vi.fn();
  render(
    <BlobPreview
      dataBase64="AQID"
      mimeType="image/png"
      kind="image"
      label="remote image"
      onError={onError}
    />,
  );
  const image = screen.getByRole("img", { name: "remote image" });
  expect(image.getAttribute("src")).toBe("blob:media-1");
  fireEvent.error(image);
  expect(screen.getByRole("img", { name: "remote image" }).getAttribute("src"))
    .toBe("data:image/png;base64,AQID");
  expect(onError).not.toHaveBeenCalled();
  platform.mockRestore();
});

it("keeps a fallback for a 2 MiB remote image on iOS", () => {
  const platform = vi.spyOn(Capacitor, "getPlatform").mockReturnValue("ios");
  const dataBase64 = Buffer.alloc(2 * 1024 * 1024).toString("base64");
  const onError = vi.fn();
  render(
    <BlobPreview
      dataBase64={dataBase64}
      mimeType="image/png"
      kind="image"
      label="large remote image"
      onError={onError}
    />,
  );
  const image = screen.getByRole("img", { name: "large remote image" });
  fireEvent.error(image);
  expect(screen.getByRole("img", { name: "large remote image" }).getAttribute("src"))
    .toMatch(/^data:image\/png;base64,A+={0,2}$/);
  expect(onError).not.toHaveBeenCalled();
  platform.mockRestore();
});

it("falls back from blob media to a data URL on Android", async () => {
  const platform = vi.spyOn(Capacitor, "getPlatform").mockReturnValue("android");
  const onError = vi.fn();
  render(
    <BlobPreview
      dataBase64="AA=="
      mimeType="audio/mpeg"
      kind="audio"
      label="clip"
      onError={onError}
    />,
  );
  const audio = await screen.findByLabelText("clip");
  expect(audio.getAttribute("src")).toBe("blob:media-1");
  fireEvent.error(audio);
  expect((await screen.findByLabelText("clip")).getAttribute("src")).toBe("data:audio/mpeg;base64,AA==");
  expect(onError).not.toHaveBeenCalled();
  platform.mockRestore();
});

it("uses original remote Blobs directly and revokes their URL without base64 conversion", () => {
  const blob = new Blob([new Uint8Array([0, 1, 255])], { type: "image/heic" });
  const error = vi.fn();
  const view = render(<BlobPreview blob={blob} mimeType="image/heic" kind="image" label="original" onError={error} />);
  expect(URL.createObjectURL).toHaveBeenCalledWith(blob);
  expect(screen.getByRole("img").getAttribute("src")).toBe("blob:media-1");
  fireEvent.error(screen.getByRole("img"));
  expect(error).toHaveBeenCalledWith("图片解码失败");
  view.unmount(); expect(URL.revokeObjectURL).toHaveBeenCalledWith("blob:media-1");
});


it("renews a direct signed media URL once and preserves playback position", async () => {
  const refresh = vi.fn().mockResolvedValue({ getUrl: "https://bucket.qiniucs.com/remote-files/r/new", expiresAt: Date.now() + 60000, revision: "v1" });
  const source = { getUrl: "https://bucket.qiniucs.com/remote-files/r/old", expiresAt: Date.now() + 60000, revision: "v1", refresh };
  const onError = vi.fn();
  render(<BlobPreview remoteSource={source as never} kind="video" mimeType="video/mp4" label="signed clip" onError={onError} />);
  const video = screen.getByLabelText("signed clip") as HTMLVideoElement;
  expect(video.getAttribute("src")).toBe(source.getUrl);
  expect(URL.createObjectURL).not.toHaveBeenCalled();
  Object.defineProperty(video, "duration", { value: 100, configurable: true });
  fireEvent.loadedMetadata(video);
  video.currentTime = 37;
  fireEvent.timeUpdate(video);
  fireEvent.error(video);
  await waitFor(() => expect(video.getAttribute("src")).toContain("/new"));
  video.currentTime = 0;
  fireEvent.timeUpdate(video);
  fireEvent.loadedMetadata(video);
  expect(video.currentTime).toBe(37);
  fireEvent.error(video);
  expect(refresh).toHaveBeenCalledOnce();
  expect(onError).toHaveBeenCalledOnce();
});
