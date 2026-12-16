// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { ArtifactDelivery } from "./ArtifactDelivery";
import { Md } from "./Md";
import { MobileChatRow } from "./MobileChatRow";

const reviewCss = readFileSync(resolve("src/styles/review.css"), "utf8");
const thumbnailCss = readFileSync(resolve("src/components/MediaThumbnail.css"), "utf8");
const lightboxCss = readFileSync(resolve("src/components/ImageLightbox.css"), "utf8");
vi.mock("../localFiles", async (original) => ({
  ...await original<typeof import("../localFiles")>(),
  readLocalFilePreview: vi.fn(async () => ({ kind: "video", mimeType: "video/mp4", dataBase64: "AA==", content: null })),
}));

afterEach(() => {
  cleanup();
  document.head.querySelectorAll("style").forEach((style) => style.remove());
  vi.unstubAllGlobals();
});

it.each(["before", "after"])("bounds chat images and keeps videos as file cards with global CSS loaded %s", (order) => {
  const style = document.createElement("style");
  style.textContent = order === "before" ? reviewCss + thumbnailCss + lightboxCss : thumbnailCss + lightboxCss + reviewCss;
  document.head.append(style);
  vi.stubGlobal("IntersectionObserver", undefined);
  vi.stubGlobal("URL", class extends URL {
    static createObjectURL = vi.fn(() => "blob:video");
    static revokeObjectURL = vi.fn();
  });
  render(<>
    <Md>{"![竖版海报](https://example.com/portrait.png)"}</Md>
    <MobileChatRow message={{ id: "mobile", role: "assistant", content: "![横版图片](https://example.com/landscape.png)" }} active={false} onDelete={() => {}} />
    <ArtifactDelivery artifact={{ id: "video", sessionId: "s", path: "/work/clip.mp4", kind: "video", title: "视频", createdAt: "2026-12-15" }}
      workspacePath="/work" onOpenFile={() => {}} onError={() => {}} />
  </>);
  expect(screen.getByRole("button", { name: "打开 视频" })).toBeTruthy();
  expect(document.querySelector("video")).toBeNull();
  const media = [screen.getByRole("img", { name: "竖版海报" }), screen.getByRole("img", { name: "横版图片" })];
  for (const element of media) {
    const bounds = element.closest(".media-thumbnail-preview")!;
    expect(getComputedStyle(bounds).maxWidth).toBe("min(320px, 100%)");
    const imageStyle = getComputedStyle(element);
    expect(imageStyle.maxHeight).toBe("240px");
    expect(imageStyle.maxWidth).toBe("100%");
    expect(imageStyle.width).toBe("auto");
    expect(imageStyle.height).toBe("auto");
    expect(imageStyle.objectFit).toBe("contain");
    expect(imageStyle.borderRadius).toBe("12px");
  }
  fireEvent.click(screen.getByRole("button", { name: "放大查看 竖版海报" }));
  const enlarged = within(screen.getByRole("dialog", { name: "竖版海报" })).getByRole("img");
  expect(enlarged.closest(".media-thumbnail-preview")).toBeNull();
  expect(getComputedStyle(enlarged).height).toBe("100%");
});
