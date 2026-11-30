// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { readImagePreview } from "../localFiles";
import { ImageCopyButton } from "./ImageCopyButton";

vi.mock("../localFiles", () => ({ readImagePreview: vi.fn() }));

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it("writes the delivered PNG image to the system clipboard", async () => {
  const image = new Blob([new Uint8Array([137, 80, 78, 71])], { type: "image/png" });
  vi.mocked(readImagePreview).mockResolvedValue({
    mimeType: "image/png",
    blob: image,
    dataBase64: null,
  });
  const write = vi.fn().mockResolvedValue(undefined);
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { write },
  });
  class TestClipboardItem {
    constructor(readonly data: Record<string, Blob | Promise<Blob>>) {}
  }
  vi.stubGlobal("ClipboardItem", TestClipboardItem);

  render(
    <ImageCopyButton
      path="D:\work\generated.png"
    />,
  );

  fireEvent.click(screen.getByRole("button", { name: "复制图片" }));

  await waitFor(() => expect(write).toHaveBeenCalledOnce());
  expect(readImagePreview).toHaveBeenCalledWith(
    "D:\\work\\generated.png",
    expect.objectContaining({ download: true }),
  );
  const item = write.mock.calls[0][0][0] as TestClipboardItem;
  await expect(item.data["image/png"]).resolves.toBe(image);
  expect(await screen.findByRole("button", { name: "已复制图片" })).toBeTruthy();
});