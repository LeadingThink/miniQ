// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { SessionFileAccess } from "../sessionFileAccess";
import type { RpcClient } from "../rpc";
import { ArtifactDelivery } from "./ArtifactDelivery";

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("../runtime", () => ({ isTauriRuntime: () => true }));
const props = {
  artifact: {
    id: "generated-video", sessionId: "s", path: "videos/云海.mp4", kind: "video",
    title: "云海列车视频", createdAt: "2026-12-15T00:00:00Z",
  },
  workspacePath: "/work", onOpenFile: vi.fn(), onError: vi.fn(),
};
const path = "/work/videos/云海.mp4";
afterEach(() => { cleanup(); vi.clearAllMocks(); });

it("reveals and plays a local video without creating a preview, even if the player fails", async () => {
  render(<ArtifactDelivery {...props} />);
  expect(invoke).not.toHaveBeenCalled();
  invoke.mockRejectedValueOnce(new Error("没有关联应用"));
  fireEvent.click(screen.getByRole("button", { name: "系统播放" }));
  await waitFor(() => expect(props.onError).toHaveBeenCalledWith(expect.stringContaining("没有关联应用")));
  fireEvent.click(screen.getByRole("button", { name: "打开所在文件夹" }));
  await waitFor(() => expect(invoke).toHaveBeenCalledTimes(2));
  expect(invoke.mock.calls).toEqual([
    ["open_local_file", { path, workspacePath: "/work" }],
    ["reveal_local_file", { path, workspacePath: "/work" }],
  ]);
  expect(props.onOpenFile).not.toHaveBeenCalled();
  expect(document.querySelector("video")).toBeNull();
});

it.each(["mp4", "mov", "webm", "mkv", "avi", "m4v"])("opens only the selected %s in the preview panel", extension => {
  const name = `videos/云海.${extension}`;
  render(<ArtifactDelivery {...props} artifact={{ ...props.artifact, path: name, kind: "media" }} />);
  expect(screen.getByRole("button", { name: "系统播放" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "预览" }));
  expect(props.onOpenFile).toHaveBeenCalledExactlyOnceWith({ path: `/work/${name}`, line: null, column: null });
  expect(invoke).not.toHaveBeenCalled();
});

it("never passes a remote file to a local opener", () => {
  render(<SessionFileAccess client={{ mode: "remote" } as RpcClient} sessionId="s">
    <ArtifactDelivery {...props} />
  </SessionFileAccess>);
  expect(screen.queryByRole("button", { name: "系统播放" })).toBeNull();
  expect(screen.queryByRole("button", { name: "打开所在文件夹" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "预览" }));
  expect(props.onOpenFile).toHaveBeenCalledExactlyOnceWith({ path, line: null, column: null });
  expect(invoke).not.toHaveBeenCalled();
});
