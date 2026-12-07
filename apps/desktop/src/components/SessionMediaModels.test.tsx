// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { SessionMediaModels, SessionMediaModelList, type SessionMediaModelProps } from "./SessionMediaModels";

afterEach(cleanup);

function props(): SessionMediaModelProps {
  return {
    capabilities: {
      configured: true,
      freshness: "fresh",
      lastError: null,
      snapshot: {
        models: [
          { id: "image-a", kind: "image" },
          { id: "image-b", kind: "image" },
          { id: "speech-a", kind: "tts" },
          { id: "transcribe-a", kind: "transcription" },
        ],
      },
    },
    preferences: { image: "image-a", video: "video-a", speech: "speech-a", music: "music-a" },
    loading: false,
    error: null,
    disabled: false,
    onRetry: vi.fn(),
    onSelect: vi.fn(),
  };
}

it("exposes supported categories directly while keeping unavailable capabilities disabled", () => {
  const onKind = vi.fn();
  render(<SessionMediaModels {...props()} activeKind={null} onKind={onKind} />);
  expect(screen.queryByRole("listbox")).toBeNull();
  const image = screen.getByRole<HTMLButtonElement>("button", { name: "图片" });
  const video = screen.getByRole<HTMLButtonElement>("button", { name: "视频" });
  expect(image.disabled).toBe(false);
  expect(video.disabled).toBe(true);
  expect(screen.getByRole<HTMLButtonElement>("button", { name: "音乐" }).disabled).toBe(true);
  fireEvent.click(video);
  expect(onKind).not.toHaveBeenCalled();
  fireEvent.keyDown(image, { key: "ArrowRight" });
  expect(onKind).toHaveBeenCalledExactlyOnceWith("image");
});

it("puts the image choices inline only for touch clients", () => {
  const state = props();
  const onKind = vi.fn();
  const view = render(<SessionMediaModels {...state} activeKind="image" onKind={onKind} />);
  expect(screen.queryByRole("listbox")).toBeNull();
  view.rerender(<SessionMediaModels {...state} activeKind="image" onKind={onKind} inline />);
  expect(screen.getByRole("listbox", { name: "图片模型" })).toBeTruthy();
  fireEvent.click(screen.getByRole("option", { name: "image-b" }));
  expect(state.onSelect).toHaveBeenCalledExactlyOnceWith("image", "image-b");
  fireEvent.click(screen.getByRole("button", { name: "图片" }));
  expect(onKind).toHaveBeenCalledWith(null);
});

it("filters the full capability list and excludes transcription from speech choices", () => {
  const state = props();
  const view = render(<SessionMediaModelList {...state} kind="image" query="IMAGE-B" />);
  expect(screen.getAllByRole("option")).toHaveLength(1);
  expect(screen.getByRole("option", { name: "image-b" }).getAttribute("aria-selected")).toBe("false");
  view.rerender(<SessionMediaModelList {...state} kind="speech" />);
  expect(screen.getByRole("option", { name: "speech-a" }).getAttribute("aria-selected")).toBe("true");
  expect(screen.queryByRole("option", { name: "transcribe-a" })).toBeNull();
});

it.each([
  { disabled: true, loading: false, error: null },
  { disabled: false, loading: true, error: null },
  { disabled: false, loading: false, error: "offline" },
])("prevents media selection while unavailable: %j", (unavailable) => {
  const state = props();
  render(<SessionMediaModelList {...state} {...unavailable} kind="image" />);
  fireEvent.click(screen.getByRole("option", { name: "image-b" }));
  expect(state.onSelect).not.toHaveBeenCalled();
});

it("shows loading and retry states independently from the model catalog", () => {
  const state = props();
  const view = render(<SessionMediaModels {...state} loading activeKind={null} onKind={vi.fn()} />);
  expect(screen.getByRole("status").textContent).toContain("正在读取多模态模型");
  view.rerender(<SessionMediaModels {...state} error="offline" activeKind={null} onKind={vi.fn()} />);
  expect(screen.getByRole("alert").textContent).toContain("读取失败");
  fireEvent.click(screen.getByRole("button", { name: "重试" }));
  expect(state.onRetry).toHaveBeenCalledOnce();
});
