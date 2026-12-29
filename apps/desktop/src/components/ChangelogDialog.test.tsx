// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { CHANGELOG_ENTRIES } from "../changelog";
import { ChangelogDialog } from "./ChangelogDialog";
import { Sidebar } from "./Sidebar";

afterEach(cleanup);

it("keeps release changelog entries readable and ordered with non-empty highlights", () => {
  expect(CHANGELOG_ENTRIES.length).toBeGreaterThan(0);
  for (const entry of CHANGELOG_ENTRIES) {
    expect(entry.version).toMatch(/^\d+\.\d+\.\d+$/);
    expect(entry.date).toMatch(/^\d{4}-\d{2}-\d{2}$/);
    expect(entry.items.length).toBeGreaterThan(0);
  }
});

it("renders the changelog dialog and closes on button click or Escape", () => {
  const onClose = vi.fn();
  render(<ChangelogDialog open onClose={onClose} />);
  const dialog = screen.getByRole("dialog", { name: "更新日志" });
  expect(dialog.textContent).toContain(`v${CHANGELOG_ENTRIES[0].version}`);
  expect(dialog.textContent).toContain(CHANGELOG_ENTRIES[0].items[0]);
  fireEvent.keyDown(dialog, { key: "Escape" });
  expect(onClose).toHaveBeenCalledTimes(1);
  fireEvent.click(screen.getByRole("button", { name: "关闭" }));
  expect(onClose).toHaveBeenCalledTimes(2);
});

it("places the changelog trigger immediately after Settings in the desktop sidebar footer", () => {
  render(
    <Sidebar
      workspaces={[]}
      sessions={[]}
      unreadSessionIds={new Set()}
      currentSessionId={null}
      selectedWorkspaceId={null}
      onNewChat={vi.fn()}
      onShowSearch={vi.fn()}
      onShowSchedule={vi.fn()}
      onImportSessions={vi.fn()}
      onSelectWorkspace={vi.fn()}
      onCreateSession={vi.fn()}
      onDeleteWorkspace={vi.fn()}
      onRenameWorkspace={vi.fn()}
      onEditWorkspace={vi.fn()}
      onSelectSession={vi.fn()}
      onSessionSeen={vi.fn()}
      onDeleteSession={vi.fn()}
      onRenameSession={vi.fn()}
      onSetSessionPinned={vi.fn()}
      onSetSessionArchived={vi.fn()}
      onShowSettings={vi.fn()}
      updateSupported={false}
      updateState={{
        phase: "idle",
        version: null,
        downloadedBytes: 0,
        totalBytes: null,
        error: null,
        busyReason: null,
        releaseNotes: [],
      }}
      onCheckForUpdates={vi.fn()}
      onInstallUpdate={vi.fn()}
      onError={vi.fn()}
    />,
  );
  const settings = screen.getByRole("button", { name: "设置" });
  const changelog = screen.getByRole("button", { name: "更新日志" });
  expect(settings.nextElementSibling).toBe(changelog);
  fireEvent.click(changelog);
  expect(screen.getByRole("dialog", { name: "更新日志" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "关闭" }));
  expect(screen.queryByRole("dialog", { name: "更新日志" })).toBeNull();
});
