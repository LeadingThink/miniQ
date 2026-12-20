// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { RpcClient } from "../rpc";
import type { Message, Session, Workspace } from "../types";
import { relativeAge } from "../time";
import { PALETTE_RECENT_KEY, SearchOverlay, type PaletteCommand } from "./Search";

const workspace: Workspace = {
  id: "w1",
  path: "/tmp/alpha",
  additionalPaths: [],
  name: "Alpha 项目",
  createdAt: "2024-01-01T00:00:00Z",
  updatedAt: "2024-01-01T00:00:00Z",
};

function session(id: string, title: string, updatedAt: string): Session {
  return {
    id,
    workspaceId: "w1",
    workingDirectory: "/tmp/alpha",
    title,
    status: "idle",
    pinned: false,
    archived: false,
    createdAt: updatedAt,
    updatedAt,
  } as Session;
}

const sessions = [
  session("s1", "重构登录流程", "2024-03-02T00:00:00Z"),
  session("s2", "修复设置页崩溃", "2024-03-01T00:00:00Z"),
];

function setup(overrides: { commands?: PaletteCommand[]; client?: RpcClient; sessions?: Session[]; workspaces?: Workspace[] } = {}) {
  const onSelectSession = vi.fn();
  const onClose = vi.fn();
  const openSettings = vi.fn();
  const commands: PaletteCommand[] = overrides.commands ?? [
    { id: "settings", label: "打开设置", hint: "⌘,", icon: "settings", run: openSettings },
    { id: "new", label: "新建对话", icon: "new", run: vi.fn(), shortcut: "⌘N" },
  ];
  render(
    <SearchOverlay
      sessions={overrides.sessions ?? sessions}
      workspaces={overrides.workspaces ?? [workspace]}
      commands={commands}
      client={overrides.client}
      onSelectSession={onSelectSession}
      onClose={onClose}
    />,
  );
  const input = screen.getByRole("combobox");
  return { input, onSelectSession, onClose, openSettings };
}

const activeOption = () => {
  const input = screen.getByRole("combobox");
  const id = input.getAttribute("aria-activedescendant");
  return id ? document.getElementById(id) : null;
};

beforeEach(() => localStorage.clear());
afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
});

it("is a labelled modal with commands and recent sessions when empty", () => {
  const { input } = setup();
  expect(screen.getByRole("dialog", { name: "搜索与命令" }).getAttribute("aria-modal")).toBe("true");
  expect(document.activeElement).toBe(input);
  const listbox = screen.getByRole("listbox");
  expect(within(listbox).getByText("命令")).toBeTruthy();
  expect(within(listbox).getByText("最近会话")).toBeTruthy();
  expect(within(listbox).getByText("⌘N").tagName).toBe("KBD");
  expect(activeOption()?.textContent).toContain("打开设置");
});

it("moves through options with arrow keys, wraps, and activates with Enter", () => {
  const { input, onSelectSession, onClose } = setup();
  const options = screen.getAllByRole("option");
  expect(options.length).toBe(4);
  fireEvent.keyDown(input, { key: "ArrowDown" });
  expect(activeOption()?.textContent).toContain("新建对话");
  fireEvent.keyDown(input, { key: "ArrowDown" });
  expect(activeOption()?.textContent).toContain("重构登录流程");
  expect(activeOption()?.getAttribute("aria-selected")).toBe("true");
  fireEvent.keyDown(input, { key: "ArrowUp" });
  fireEvent.keyDown(input, { key: "ArrowUp" });
  fireEvent.keyDown(input, { key: "ArrowUp" });
  expect(activeOption()?.textContent).toContain("修复设置页崩溃");
  fireEvent.keyDown(input, { key: "Enter" });
  expect(onClose).toHaveBeenCalledOnce();
  expect(onSelectSession).toHaveBeenCalledWith("s2");
  expect(JSON.parse(localStorage.getItem(PALETTE_RECENT_KEY) ?? "[]")).toEqual(["session:s2"]);
});

it("does not activate a result while a mobile IME composition is active", () => {
  const { input, onSelectSession, onClose } = setup({ commands: [] });
  fireEvent.change(input, { target: { value: "重构登录" } });
  fireEvent.keyDown(input, { key: "Enter", isComposing: true });
  expect(onSelectSession).not.toHaveBeenCalled();
  expect(onClose).not.toHaveBeenCalled();
  fireEvent.keyDown(input, { key: "Enter" });
  expect(onSelectSession).toHaveBeenCalledWith("s1");
  expect(onClose).toHaveBeenCalledOnce();
});

it("fuzzy filters across sections and resets the active item", () => {
  const { input, openSettings } = setup();
  fireEvent.change(input, { target: { value: "设置" } });
  const listbox = screen.getByRole("listbox");
  expect(within(listbox).getByText("命令")).toBeTruthy();
  expect(within(listbox).getByText("会话")).toBeTruthy();
  expect(screen.getAllByRole("option")).toHaveLength(2);
  expect(activeOption()?.textContent).toContain("打开设置");
  expect(listbox.querySelector("mark")?.textContent).toBe("设置");
  fireEvent.keyDown(input, { key: "Enter" });
  expect(openSettings).toHaveBeenCalledOnce();
});

it("finds an additional project path and a full long session title", () => {
  const remoteWorkspace = {
    ...workspace,
    id: "remote-workspace",
    path: "/srv/partner-project",
    additionalPaths: ["/srv/customer-assets"],
  };
  const title = "检查远程电脑里的企业路演宣传视频最终完整版并修复最后一页的中文标题";
  const remoteSession = { ...session("remote-session", title, "2024-03-03T00:00:00Z"), workspaceId: remoteWorkspace.id };
  const { input, onSelectSession } = setup({
    sessions: [remoteSession],
    workspaces: [remoteWorkspace],
  });

  fireEvent.change(input, { target: { value: "customer-assets" } });
  expect(screen.getByRole("option").textContent).toContain(remoteWorkspace.name);
  fireEvent.change(input, { target: { value: "最后一页的中文标题" } });
  expect(screen.getByRole("option").textContent).toContain(title);
  fireEvent.keyDown(input, { key: "Enter" });
  expect(onSelectSession).toHaveBeenCalledWith("remote-session");
});

it("shows recently used entries first", () => {
  localStorage.setItem(PALETTE_RECENT_KEY, JSON.stringify(["cmd:new"]));
  setup();
  expect(screen.getByText("最近使用")).toBeTruthy();
  expect(activeOption()?.textContent).toContain("新建对话");
});

it("shows an empty state for no matches and closes on Escape", () => {
  const { input, onClose } = setup();
  fireEvent.change(input, { target: { value: "zzzzqq" } });
  expect(screen.getByRole("status").textContent).toContain("没有匹配的结果");
  expect(input.getAttribute("aria-activedescendant")).toBeNull();
  fireEvent.keyDown(input, { key: "Enter" });
  expect(onClose).not.toHaveBeenCalled();
  fireEvent.keyDown(document, { key: "Escape" });
  expect(onClose).toHaveBeenCalledOnce();
});

it("pairs each message with its own project and message time even for identical session titles", async () => {
  const second = { ...sessions[1], title: sessions[0].title, workspaceId: "w2" };
  const createdAt = "2024-01-15T12:00:00Z";
  const matches = [second, sessions[0]].map(({ id }) => ({
    id: `msg-${id}`, sessionId: id, content: "部署说明", createdAt,
  }));
  const call = vi.fn().mockResolvedValue({ matches });
  const { input, onSelectSession } = setup({
    client: { call } as unknown as RpcClient,
    sessions: [sessions[0], second],
    workspaces: [workspace, { ...workspace, id: "w2", name: "Beta 项目" }],
  });
  fireEvent.change(input, { target: { value: "部署说明" } });
  const rows = await screen.findAllByRole("option");
  expect(rows.map((row) => row.querySelector(".search-result-meta")?.textContent)).toEqual([
    `Beta 项目 · ${relativeAge(createdAt)}`,
    `Alpha 项目 · ${relativeAge(createdAt)}`,
  ]);
  expect(rows.map((row) => row.querySelector(".search-result-project")?.textContent)).toEqual([
    "Beta 项目",
    "Alpha 项目",
  ]);
  fireEvent.keyDown(input, { key: "Enter" });
  expect(onSelectSession).toHaveBeenCalledWith(second.id);
  expect(call).toHaveBeenCalledOnce();
});

it("keeps the timestamp without a separator when the project is missing", async () => {
  const createdAt = "2024-01-15T12:00:00Z";
  const call = vi.fn().mockResolvedValue({
    matches: [{ id: "m1", sessionId: "s1", content: "部署说明", createdAt }],
  });
  const { input } = setup({ client: { call } as unknown as RpcClient, workspaces: [] });
  fireEvent.change(input, { target: { value: "部署说明" } });
  const row = await screen.findByRole("option");
  expect(row.querySelector(".search-result-meta")?.textContent).toBe(relativeAge(createdAt));
});

it("shows the full project name and opens a message result in a coarse-pointer WebView", async () => {
  vi.stubGlobal("matchMedia", () => Object.assign(new EventTarget(), { matches: true }));
  const match = {
    id: "m1",
    sessionId: "s1",
    content: "远程手机也能找到这段部署说明",
    createdAt: "2024-03-02T00:00:00Z",
  } as Message;
  const call = vi.fn().mockResolvedValue({ matches: [match] });
  const name = "远程电脑上的企业路演宣传视频最终完整版";
  const { input, onSelectSession } = setup({
    client: { call, mode: "remote" } as unknown as RpcClient,
    workspaces: [{ ...workspace, name }],
  });

  fireEvent.change(input, { target: { value: "部署说明" } });

  await waitFor(() => expect(call).toHaveBeenCalledWith("session.search", { query: "部署说明", limit: 10 }));
  expect(screen.getByText("消息内容")).toBeTruthy();
  expect(screen.getByText(/远程手机也能找到这段部署说明/)).toBeTruthy();
  const row = screen.getByRole("option");
  expect(within(row).getByTitle(name).textContent).toBe(name);
  fireEvent.click(row);
  expect(onSelectSession).toHaveBeenCalledWith(match.sessionId);
});
