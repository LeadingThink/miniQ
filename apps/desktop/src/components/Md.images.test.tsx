// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { SessionFileAccess } from "../sessionFileAccess";
import { MarkdownLocalFilesContext } from "../markdownPolicy";
import type { RpcClient } from "../rpc";
import { Md } from "./Md";

const read = vi.hoisted(() => vi.fn());
vi.mock("../localFiles", async (original) => ({
  ...await original<typeof import("../localFiles")>(),
  readLocalFilePreview: read,
}));
beforeEach(() => {
  read.mockReset().mockResolvedValue({ kind: "image", mimeType: "image/png", dataBase64: "AA==", content: null });
  vi.stubGlobal("IntersectionObserver", undefined);
  vi.stubGlobal("URL", class extends URL {
    static createObjectURL = vi.fn(() => "blob:chat-image");
    static revokeObjectURL = vi.fn();
  });
});
afterEach(() => { cleanup(); vi.unstubAllGlobals(); });

it.each([false, true])("loads chat images outside the workspace without local grants (streaming=%s)", async (streaming) => {
  const client = { mode: "local" } as RpcClient;
  render(<SessionFileAccess client={client} sessionId="main" workspacePath="/work" workspacePaths={["/attached"]}>
    <Md workspacePath="/work" streaming={streaming}>{"![图表](/output/chart.png)\n\n![相对图片](images/chart.png)"}</Md>
  </SessionFileAccess>);
  await waitFor(() => expect(screen.getByRole("img", { name: "图表" }).getAttribute("src")).toBe("blob:chat-image"));
  expect(read).toHaveBeenCalledWith("/output/chart.png", "/work", expect.objectContaining({ client, sessionId: "main", signal: expect.any(AbortSignal), download: true }));
  expect(read).toHaveBeenCalledWith("/work/images/chart.png", "/work", expect.anything());
  const thumbnail = screen.getByRole("button", { name: "放大查看 图表" });
  thumbnail.focus();
  fireEvent.click(thumbnail);
  expect(within(screen.getByRole("dialog", { name: "图表" })).getByRole("img").getAttribute("src")).toBe("blob:chat-image");
  expect(read).toHaveBeenCalledTimes(2);
  fireEvent.keyDown(screen.getByRole("button", { name: "关闭图片预览" }), { key: "Escape" });
  expect(screen.queryByRole("dialog")).toBeNull();
  expect(document.activeElement).toBe(thumbnail);
});

it("loads a Windows image from a chat with only a workspace path", async () => {
  render(<Md workspacePath="D:/work">{"![标记](D:/work/图.png)"}</Md>);
  await waitFor(() => expect(screen.getByRole("img").getAttribute("src")).toBe("blob:chat-image"));
  expect(read).toHaveBeenCalledWith("D:/work/图.png", "D:/work", expect.anything());
});

it.each([false, true])("opens external thumbnails without a workspace (streaming=%s)", (streaming) => {
  render(<Md streaming={streaming}>{"![网页图片](https://example.com/chart.png)"}</Md>);
  expect(screen.getByRole("img").getAttribute("src")).toBe("https://example.com/chart.png");
  fireEvent.click(screen.getByRole("button", { name: "放大查看 网页图片" }));
  expect(within(screen.getByRole("dialog", { name: "网页图片" })).getByRole("img").getAttribute("src")).toBe("https://example.com/chart.png");
  expect(read).not.toHaveBeenCalled();
});

it.each([false, true])("keeps cloud images outside the local file scope (streaming=%s)", (streaming) => {
  const client = { mode: "local" } as RpcClient;
  render(<SessionFileAccess client={client} sessionId="main" workspacePath="/work" workspacePaths={["/attached"]}>
    <MarkdownLocalFilesContext.Provider value={false}>
      <Md workspacePath="/work" streaming={streaming}>{"![本地图片](/output/chart.png)\n\n![相对图片](images/chart.png)\n\n![网页图片](https://example.com/chart.png)"}</Md>
    </MarkdownLocalFilesContext.Provider>
  </SessionFileAccess>);
  expect(screen.getByRole("img", { name: "网页图片" }).getAttribute("src")).toBe("https://example.com/chart.png");
  expect(screen.getByRole("img", { name: "本地图片" }).getAttribute("src")).toBeNull();
  expect(screen.getByRole("img", { name: "相对图片" }).getAttribute("src")).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "放大查看 网页图片" }));
  expect(within(screen.getByRole("dialog", { name: "网页图片" })).getByRole("img").getAttribute("src")).toBe("https://example.com/chart.png");
  expect(read).not.toHaveBeenCalled();
});
