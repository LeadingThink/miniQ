import { beforeEach, expect, it, vi } from "vitest";
import { writeLocalTextFile } from "./localFiles";

const invoke = vi.hoisted(() => vi.fn());
vi.mock("./runtime", () => ({ isTauriRuntime: () => true }));
vi.mock("@tauri-apps/api/core", () => ({ invoke }));

beforeEach(() => invoke.mockReset());

it.each(["/workspace", null])("saves complete external text without grants (workspace=%s)", async (workspacePath) => {
  invoke.mockResolvedValue(undefined);
  const content = "完整的文本内容\n".repeat(10_000);
  await writeLocalTextFile(
    "/cache/已粘贴的文本.txt",
    content,
    workspacePath,
  );
  expect(invoke).toHaveBeenCalledExactlyOnceWith("write_local_text_file", {
    path: "/cache/已粘贴的文本.txt",
    content,
    workspacePath: workspacePath ?? "",
  });
});
