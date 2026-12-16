// @vitest-environment jsdom
import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { useFilePreview } from "./useFilePreview";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("../runtime", () => ({ isTauriRuntime: () => true }));
afterEach(() => { cleanup(); invoke.mockReset(); });

const target = { path: "/work/clip.MP4", line: null, column: null };
const handle = { id: "clip", path: target.path, mimeType: "video/mp4", size: 2 ** 30, url: "http://127.0.0.1:1234/clip/video" };

it("streams one selected local video and never reopens it when returning to the session", async () => {
  invoke.mockImplementation(async (command, args) => {
    if (command === "local_path_kind") return "file";
    if (command === "open_video_preview") return { ...handle, id: args.path, path: args.path };
    if (command !== "close_video_preview") throw new Error(command);
  });
  const view = renderHook((id) => useFilePreview("/work", id), { initialProps: "a" });
  await act(() => view.result.current.openFile(target));
  expect(view.result.current.state).toMatchObject({ kind: "video", dataBase64: null, localVideoUrl: handle.url, size: handle.size });
  const second = { ...target, path: "/work/next.mov" };
  await act(() => view.result.current.openFile(second));
  expect(invoke).toHaveBeenCalledWith("close_video_preview", { id: target.path });
  view.rerender("b");
  expect(invoke).toHaveBeenCalledWith("close_video_preview", { id: second.path });
  invoke.mockClear();
  view.rerender("a");
  expect(view.result.current.tabs).toHaveLength(2);
  expect(view.result.current.state.open).toBe(false);
  expect(invoke).not.toHaveBeenCalled();
  await act(async () => view.result.current.reopen());
  expect(invoke).toHaveBeenCalledWith("open_video_preview", { path: second.path, workspacePath: "/work" });
  act(() => view.result.current.close());
  expect(invoke).toHaveBeenCalledWith("close_video_preview", { id: second.path });
});

it("revokes a late stream even when the preview was closed before opening completed", async () => {
  let finish!: (value: typeof handle) => void;
  const pending = new Promise<typeof handle>(resolve => { finish = resolve; });
  invoke.mockResolvedValueOnce("file").mockReturnValueOnce(pending);
  const view = renderHook(() => useFilePreview("/work", "a"));
  let opening!: Promise<void>;
  await act(async () => { opening = view.result.current.openFile(target); });
  await waitFor(() => expect(invoke).toHaveBeenCalledTimes(2));
  act(() => view.result.current.close());
  finish(handle);
  await opening;
  expect(invoke).toHaveBeenLastCalledWith("close_video_preview", { id: handle.id });
  expect(view.result.current.state.open).toBe(false);
});
