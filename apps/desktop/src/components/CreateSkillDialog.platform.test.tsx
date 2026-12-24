// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { RpcClient } from "../rpc";
import { HostRpcClient } from "../hostRpc";
import { SkillsPanel } from "./Skills";

vi.mock("./ui/Toast", () => ({ useToast: () => vi.fn(), showUndoToast: vi.fn() }));
afterEach(() => { cleanup(); vi.restoreAllMocks(); });

it.each(["desktop", "remote web/mobile", "SSH host"])(
  "creates, reviews and saves a skill through the execution target on %s", async (entry) => {
    const root = new RpcClient();
    vi.spyOn(root, "mode", "get").mockReturnValue(entry === "desktop" ? "local" : "remote");
    const client = entry === "SSH host" ? new HostRpcClient(root, "host-a") : root;
    const content = "---\nname: weekly-report\ndescription: 生成周报草稿\n---\n完整的技能步骤。";
    const validation = { valid: true, name: "weekly-report", existingSkill: false, checks: [] };
    let saved = false;
    let enabled = false;
    const route = vi.fn(async (method: string, params?: unknown) => {
      switch (method) {
        case "skill.list": return { skills: saved ? [{
          name: "weekly-report", displayName: "周报整理", description: "生成周报草稿",
          version: 1, origin: "user", source: "user", enabled,
        }] : [] };
        case "skill.create": return { id: "create-a", state: "running" };
        case "skill.job.get": return { id: "create-a", state: "completed", result: { content, validation } };
        case "skill.validate": return validation;
        case "skill.save":
          expect(params).toEqual({ content });
          saved = true;
          return { name: "weekly-report" };
        case "skill.setEnabled":
          expect(params).toEqual({ name: "weekly-report", enabled: true });
          enabled = true;
          return { name: "weekly-report", enabled };
        default: throw new Error(method);
      }
    });
    const call = vi.spyOn(root, "call").mockImplementation(async (method, params) => {
      if (entry === "SSH host") {
        expect(method).toBe("host.call");
        const forwarded = params as { hostId: string; method: string; params?: unknown };
        expect(forwarded.hostId).toBe("host-a");
        return route(forwarded.method, forwarded.params) as never;
      }
      return route(method, params) as never;
    });
    render(<SkillsPanel client={client} workspaceId={null} />);
    await screen.findByText("还没有技能");
    fireEvent.click(screen.getByRole("button", { name: "新建技能" }));
    fireEvent.change(screen.getByLabelText("这个技能要做什么？"), { target: { value: "每周五整理周报" } });
    fireEvent.click(screen.getByRole("button", { name: "生成草稿" }));
    expect((await screen.findByLabelText<HTMLTextAreaElement>("技能内容（SKILL.md）")).value).toBe(content);
    expect(saved).toBe(false);
    expect(route).toHaveBeenCalledWith("skill.job.get", { jobId: "create-a" });
    await waitFor(() => expect(route).toHaveBeenCalledWith("skill.validate", { content }));
    fireEvent.click(screen.getByRole("button", { name: "保存技能" }));
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    expect(await screen.findByText("周报整理")).toBeTruthy();
    expect(route.mock.calls.filter(([method]) => method === "skill.save")).toHaveLength(1);
    fireEvent.click(screen.getByRole("switch", { name: "启用周报整理" }));
    await waitFor(() => expect(route.mock.calls.filter(([method]) => method === "skill.setEnabled")).toHaveLength(1));
    expect(call.mock.calls.some(([method]) => method.startsWith("browser_") || method.startsWith("computer_"))).toBe(false);
  },
);
