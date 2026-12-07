import { beforeEach, expect, it, vi } from "vitest";
import {
  convertOfficePreview,
  localPathKind,
  openLocalFile,
  readLocalFilePreview,
  readLocalTextFile,
  revealLocalFile,
} from "./localFiles";
import { fileOpenApplications, openLocalFileWith, saveLocalFileAs } from "./linkActions";
import { readRemoteFile } from "./remoteFiles";
import type { RpcClient } from "./rpc";

const native = vi.hoisted(() => ({ enabled: true, invoke: vi.fn() }));
vi.mock("./runtime", () => ({ isTauriRuntime: () => native.enabled }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: native.invoke }));
vi.mock("./remoteFiles", () => ({ readRemoteFile: vi.fn() }));
beforeEach(() => { vi.clearAllMocks(); native.enabled = true; });

// Exercise the shared IPC contract for the three desktop path conventions.
it.each([
  ["macOS", "/Users/me/Desktop/报销/打款模板.xlsx"],
  ["Windows", "D:\\报销\\打款模板.xlsx"],
  ["Linux", "/home/me/Documents/报销/打款模板.xlsx"],
])("opens, reveals and previews external files on %s without a workspace", async (_platform, path) => {
  await openLocalFile(path);
  await revealLocalFile(path);
  await localPathKind(path);
  await readLocalFilePreview(path);
  await readLocalTextFile(path);
  for (const command of ["open_local_file", "reveal_local_file", "local_path_kind", "read_local_file_preview", "read_local_text_file"]) {
    expect(native.invoke).toHaveBeenCalledWith(command, { path, workspacePath: "" });
  }
  expect(readRemoteFile).not.toHaveBeenCalled();
});

it("keeps native save-as and application selection available outside a workspace", async () => {
  const path = "/outside/report.pdf";
  await fileOpenApplications(path, {});
  await openLocalFileWith(path, "preview", {});
  await saveLocalFileAs(path, {});
  expect(native.invoke.mock.calls).toEqual([
    ["file_open_applications", { path, workspacePath: "" }],
    ["open_local_file_with", { path, workspacePath: "", applicationId: "preview" }],
    ["save_local_file_as", { path, workspacePath: "" }],
  ]);
});

it("passes external legacy Office paths to the native converter without grants", async () => {
  await convertOfficePreview("D:/outside/报销.xls");
  expect(native.invoke).toHaveBeenCalledWith("convert_office_preview", {
    path: "D:/outside/报销.xls", workspacePath: "",
  });
});

it.each([false, true])("keeps authenticated remote reads on RPC (desktop=%s)", async (desktop) => {
  native.enabled = desktop;
  const options = { client: { mode: "remote" } as RpcClient, sessionId: "session" };
  await readLocalFilePreview("/outside/remote.pdf", undefined, options);
  expect(readRemoteFile).toHaveBeenCalledWith("/outside/remote.pdf", options);
  expect(native.invoke).not.toHaveBeenCalled();
});

it("does not give browser or mobile clients a native filesystem bridge", async () => {
  native.enabled = false;
  await expect(readLocalTextFile("/outside/report.txt")).rejects.toThrow("桌面应用");
  await expect(localPathKind("/outside")).rejects.toThrow("桌面应用");
  expect(native.invoke).not.toHaveBeenCalled();
});
