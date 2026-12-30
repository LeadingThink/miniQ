// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { UnifiedSidebar } from "./UnifiedSidebar";
import { useDesktopHost } from "../desktopHost";
import { emptyCatalog, hostKey } from "../hostWorkspace";
import type { MiniqAppController } from "../hooks/useMiniqApp";
import type { SidebarHostGroup } from "./Sidebar";

vi.mock("../desktopHost", () => ({ useDesktopHost: vi.fn() }));
const captured = vi.hoisted<{ app?: { catalog: { sessions: Array<{ workspaceId: string }> } } }>(() => ({}));
vi.mock("./AppSidebar", () => {
  return {
    AppSidebar: ({ app, hostGroups }: { app: { catalog: { sessions: Array<{ workspaceId: string }> } }, hostGroups: SidebarHostGroup[] }) => {
      captured.app = app;
      return <>
        {hostGroups.map((host) => <button key={host.key} onClick={host.onRetry}>{host.label}: {host.catalogStatus} {host.catalogError}</button>)}
      </>;
    },
  };
});
afterEach(cleanup);

it("keeps no-project sessions in the empty workspace scope", () => {
  const session = { id: "session", workspaceId: "", title: "最近", status: "idle" };
  vi.mocked(useDesktopHost).mockReturnValue({
    catalogs: { [hostKey(null)]: { ...emptyCatalog(null, "本机"), catalogStatus: "ready", workspaces: [], sessions: [session] } },
    root: { mode: "local" }, host: null,
  } as unknown as NonNullable<ReturnType<typeof useDesktopHost>>);
  const app = { catalog: {}, navigation: {}, actions: {}, client: {} } as unknown as MiniqAppController;
  render(<UnifiedSidebar app={app} />);
  expect(captured.app?.catalog.sessions[0]?.workspaceId).toBe("");
});

it("passes catalog failure state through and catches a rejected project retry for the correct host", async () => {
  const cause = new Error("retry failed");
  const refreshCatalog = vi.fn().mockRejectedValue(cause);
  const reportHostError = vi.fn();
  vi.mocked(useDesktopHost).mockReturnValue({
    catalogs: { [hostKey("ssh")]: { ...emptyCatalog("ssh", "服务器"), catalogStatus: "error", catalogError: "首次失败" } },
    root: { mode: "local" }, host: null, refreshCatalog, reportHostError,
  } as unknown as NonNullable<ReturnType<typeof useDesktopHost>>);
  const app = { catalog: {}, navigation: {}, actions: {}, client: {} } as unknown as MiniqAppController;
  render(<UnifiedSidebar app={app} />);
  fireEvent.click(screen.getByRole("button", { name: "服务器: error 首次失败" }));
  await waitFor(() => expect(reportHostError).toHaveBeenCalledWith("ssh", cause));
  expect(refreshCatalog).toHaveBeenCalledExactlyOnceWith("ssh");
});
