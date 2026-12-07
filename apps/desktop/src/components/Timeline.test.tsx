// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { renderToStaticMarkup } from "react-dom/server";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Artifact, Message, Question, ToolCall, TurnPlan, TurnProgress } from "../types";
import type { PendingApproval } from "../hooks/useSessionFeed";
import type { RpcClient } from "../rpc";
import { Timeline } from "./Timeline";
import { QueueBar } from "./QueueBar";

const dialog = vi.hoisted(() => ({ open: vi.fn() }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: dialog.open }));

const noop = () => undefined;
const asyncNoop = async () => undefined;

afterEach(() => {
  cleanup();
  dialog.open.mockReset();
  delete (window as Window & { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__;
});

function renderTimeline(options: {
  messages?: Message[];
  toolCalls?: ToolCall[];
  busy?: boolean;
  streamingText?: string;
  turnProgress?: TurnProgress | null;
  plan?: { content: string; status: "pending" | "in_progress" | "completed" }[];
  turnPlans?: TurnPlan[];
  questions?: Question[];
  approvals?: PendingApproval[];
  artifacts?: Artifact[];
  client?: RpcClient;
  sessionId?: string;
  title?: string;
}) {
  return renderToStaticMarkup(
    <Timeline
      messages={options.messages ?? []}
      client={options.client}
      sessionId={options.sessionId}
      title={options.title}
      toolCalls={options.toolCalls ?? []}
      approvals={options.approvals ?? []}
      questions={options.questions ?? []}
      plan={options.plan ?? []}
      turnPlans={options.turnPlans}
      artifacts={options.artifacts ?? []}
      queue={[]}
      streamingText={options.streamingText ?? ""}
      turnProgress={options.turnProgress ?? null}
      busy={options.busy ?? false}
      onResolveApproval={noop}
      onResolveQuestion={noop}
      onRollback={noop}
      onOpenFile={noop}
      onOpenUrl={noop}
      onSteerQueued={asyncNoop}
      onRemoveQueued={asyncNoop}
      onUpdateQueued={asyncNoop}
      onRewrite={async () => true}
      onError={noop}
    />,
  );
}

describe("Timeline execution flow", () => {
  it("keeps the compact context above the single scrollable transcript", () => {
    const html = renderTimeline({
      client: {} as RpcClient,
      sessionId: "session-1",
      title: "检查服务状态",
    });
    const context = html.indexOf('data-testid="conversation-context"');
    const toolbar = html.indexOf('aria-label="会话记录工具栏"');
    const shell = html.indexOf('class="timeline-shell"');
    const transcript = html.indexOf('class="timeline"');
    expect(context).toBeGreaterThanOrEqual(0);
    expect(toolbar).toBeGreaterThan(context);
    expect(shell).toBeGreaterThan(toolbar);
    expect(transcript).toBeGreaterThan(shell);
    expect(html).toContain("检查服务状态");
    expect(html).not.toContain(">会话<");
    const contextClose = html.indexOf('class="timeline-shell"');
    expect(html.slice(context, contextClose)).toContain('aria-label="会话记录工具栏"');
  });

  it("does not reserve a goal row when a session cannot edit goals", () => {
    const html = renderTimeline({ title: "只读会话" });
    expect(html).not.toContain('data-testid="session-goal"');
  });

  it("places generated artifacts at their creation point instead of a fixed footer", () => {
    const html = renderTimeline({
      messages: [
        {
          id: "user-artifact",
          sessionId: "session-1",
          role: "user",
          content: "生成报告",
          createdAt: "2026-09-08T00:00:00Z",
        },
        {
          id: "assistant-after-artifact",
          sessionId: "session-1",
          role: "assistant",
          content: "报告已经生成",
          createdAt: "2026-09-08T00:00:02Z",
        },
      ],
      artifacts: [{
        id: "artifact-inline",
        sessionId: "session-1",
        path: "/work/report.pdf",
        kind: "pdf",
        title: "report.pdf",
        createdAt: "2026-09-08T00:00:01Z",
      }],
    });

    expect(html.indexOf("生成报告")).toBeLessThan(html.indexOf("交付产物"));
    expect(html.indexOf("交付产物")).toBeLessThan(html.indexOf("报告已经生成"));
    expect(html).not.toContain("artifacts-bar");
  });

  it("opens an inline artifact from the delivery card", () => {
    const onOpenFile = vi.fn();
    render(
      <Timeline
        messages={[]}
        toolCalls={[]}
        approvals={[]}
        questions={[]}
        plan={[]}
        artifacts={[{
          id: "artifact-open",
          sessionId: "session-1",
          path: "/work/report.pdf",
          kind: "pdf",
          title: "report.pdf",
          createdAt: "2026-09-08T00:00:00Z",
        }]}
        queue={[]}
        streamingText=""
        turnProgress={null}
        busy={false}
        onResolveApproval={noop}
        onResolveQuestion={noop}
        onRollback={noop}
        onOpenFile={onOpenFile}
        onOpenUrl={noop}
        onSteerQueued={asyncNoop}
        onRemoveQueued={asyncNoop}
        onUpdateQueued={asyncNoop}
        onRewrite={async () => true}
        onError={noop}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "打开 report.pdf" }));
    expect(onOpenFile).toHaveBeenCalledWith({
      path: "/work/report.pdf",
      line: null,
      column: null,
    });
  });

  it("shows working reply actions for an image-only response", async () => {
    const onRewrite = vi.fn().mockResolvedValue(true);
    render(
      <Timeline
        messages={[{
          id: "user-image-only",
          sessionId: "session-1",
          role: "user",
          content: "生成图片",
          createdAt: "2026-09-08T00:00:00Z",
        }]}
        toolCalls={[]}
        approvals={[]}
        questions={[]}
        plan={[]}
        artifacts={[{
          id: "artifact-image-only",
          sessionId: "session-1",
          path: "/work/generated.png",
          kind: "image",
          title: "generated.png",
          createdAt: "2026-09-08T00:00:01Z",
        }]}
        queue={[]}
        streamingText=""
        turnProgress={null}
        busy={false}
        onResolveApproval={noop}
        onResolveQuestion={noop}
        onRollback={noop}
        onOpenFile={noop}
        onOpenUrl={noop}
        onSteerQueued={asyncNoop}
        onRemoveQueued={asyncNoop}
        onUpdateQueued={asyncNoop}
        onRewrite={onRewrite}
        onError={noop}
      />,
    );

    expect(screen.getByRole("button", { name: "复制图片" })).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "重新生成" }));

    await waitFor(() => expect(onRewrite).toHaveBeenCalledWith(
      "user-image-only",
      "生成图片",
      undefined,
    ));
  });

  it("offers image copy for an empty assistant reply with an image artifact", () => {
    const write = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { write },
    });
    render(
      <Timeline
        messages={[
          {
            id: "user-image-copy",
            sessionId: "session-1",
            role: "user",
            content: "生成图片",
            createdAt: "2026-09-08T00:00:00Z",
          },
          {
            id: "assistant-image-copy",
            sessionId: "session-1",
            role: "assistant",
            content: "",
            createdAt: "2026-09-08T00:00:02Z",
          },
        ]}
        toolCalls={[]}
        approvals={[]}
        questions={[]}
        plan={[]}
        artifacts={[{
          id: "artifact-image-copy",
          sessionId: "session-1",
          path: "/work/generated.png",
          kind: "image",
          title: "generated.png",
          createdAt: "2026-09-08T00:00:01Z",
        }]}
        queue={[]}
        streamingText=""
        turnProgress={null}
        busy={false}
        onResolveApproval={noop}
        onResolveQuestion={noop}
        onRollback={noop}
        onOpenFile={noop}
        onOpenUrl={noop}
        onSteerQueued={asyncNoop}
        onRemoveQueued={asyncNoop}
        onUpdateQueued={asyncNoop}
        onRewrite={async () => true}
        onError={noop}
      />,
    );

    expect(screen.getByRole("button", { name: "复制图片" })).toBeTruthy();
    expect(screen.getAllByRole("button", { name: "复制消息" })).toHaveLength(1);
  });

  it("renders copy controls after complete user and assistant content", () => {
    const html = renderTimeline({
      messages: [
        {
          id: "user-copy",
          sessionId: "session-1",
          role: "user",
          content: "你好",
          createdAt: "2026-09-08T00:00:00Z",
        },
        {
          id: "assistant-copy",
          sessionId: "session-1",
          role: "assistant",
          content: "你好，有什么需要我帮你处理的？",
          createdAt: "2026-09-08T00:00:01Z",
        },
      ],
    });

    expect(html).toMatch(/class="message-entry user"[^>]*><div class="bubble user"><div class="sent-message-content"><span class="sent-message-text">你好<\/span><\/div><\/div><div class="message-footer"><details class="message-time">.*?<\/details><div class="message-actions"><span class="copy-control">/);
    expect(html).toContain('aria-label="修改消息"');
    expect(html).toMatch(/你好，有什么需要我帮你处理的？<\/p><\/div><\/div><div class="message-footer"><details class="message-time">.*?<\/details><div class="message-actions"><span class="copy-control">/);
    expect(html.indexOf('aria-label="复制消息"', html.indexOf("bubble assistant")))
      .toBeLessThan(html.indexOf('aria-label="重新生成"'));
  });

  it("regenerates an assistant reply from its preceding user message", async () => {
    const onRewrite = vi.fn().mockResolvedValue(true);
    render(
      <Timeline
        messages={[
          {
            id: "user-source",
            sessionId: "session-1",
            role: "user",
            content: "原问题",
            attachments: [{ path: "C:\\work\\context.txt", name: "context.txt" }],
            createdAt: "2026-09-08T00:00:00Z",
          },
          {
            id: "assistant-reply",
            sessionId: "session-1",
            role: "assistant",
            content: "原回答",
            createdAt: "2026-09-08T00:00:01Z",
          },
        ]}
        toolCalls={[]}
        approvals={[]}
        questions={[]}
        plan={[]}
        artifacts={[]}
        queue={[]}
        streamingText=""
        turnProgress={null}
        busy={false}
        onResolveApproval={noop}
        onResolveQuestion={noop}
        onRollback={noop}
        onOpenFile={noop}
        onOpenUrl={noop}
        onSteerQueued={asyncNoop}
        onRemoveQueued={asyncNoop}
        onUpdateQueued={asyncNoop}
        onRewrite={onRewrite}
        onError={noop}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "重新生成" }));

    await waitFor(() => expect(onRewrite).toHaveBeenCalledWith(
      "user-source",
      "原问题",
      ["C:\\work\\context.txt"],
    ));
  });

  it("asks before rewriting while a turn is active", () => {
    const onRewrite = vi.fn().mockResolvedValue(true);
    render(
      <Timeline
        messages={[
          {
            id: "user-source",
            sessionId: "session-1",
            role: "user",
            content: "原问题",
            createdAt: "2026-09-08T00:00:00Z",
          },
          {
            id: "assistant-reply",
            sessionId: "session-1",
            role: "assistant",
            content: "正在回答",
            createdAt: "2026-09-08T00:00:01Z",
          },
        ]}
        toolCalls={[]}
        approvals={[]}
        questions={[]}
        plan={[]}
        artifacts={[]}
        queue={[]}
        streamingText=""
        turnProgress={null}
        busy
        onResolveApproval={noop}
        onResolveQuestion={noop}
        onRollback={noop}
        onOpenFile={noop}
        onOpenUrl={noop}
        onSteerQueued={asyncNoop}
        onRemoveQueued={asyncNoop}
        onUpdateQueued={asyncNoop}
        onRewrite={onRewrite}
        onError={noop}
      />,
    );

    const editButton = screen.getByRole("button", { name: "修改消息" });
    expect(screen.queryByRole("button", { name: "重新生成" })).toBeNull();
    expect((editButton as HTMLButtonElement).disabled).toBe(false);
    fireEvent.click(editButton);
    fireEvent.change(screen.getByLabelText("修改消息内容"), { target: { value: "新问题" } });
    fireEvent.click(screen.getByRole("button", { name: "发送修改" }));
    expect(screen.getByRole("alertdialog")).toBeTruthy();
    expect(onRewrite).not.toHaveBeenCalled();
  });

  it("rewrites a user message in place with its attachments", async () => {
    const onRewrite = vi.fn().mockResolvedValue(true);
    render(
      <Timeline
        messages={[{
          id: "user-edit",
          sessionId: "session-1",
          role: "user",
          content: "原内容",
          attachments: [{ path: "C:\\work\\context.txt", name: "context.txt" }],
          createdAt: "2026-09-08T00:00:00Z",
        }]}
        toolCalls={[]}
        approvals={[]}
        questions={[]}
        plan={[]}
        artifacts={[]}
        queue={[]}
        streamingText=""
        turnProgress={null}
        busy={false}
        onResolveApproval={noop}
        onResolveQuestion={noop}
        onRollback={noop}
        onOpenFile={noop}
        onOpenUrl={noop}
        onSteerQueued={asyncNoop}
        onRemoveQueued={asyncNoop}
        onUpdateQueued={asyncNoop}
        onRewrite={onRewrite}
        onError={noop}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "修改消息" }));
    const field = screen.getByRole("textbox", { name: "修改消息内容" });
    expect(field.closest(".bubble")?.classList.contains("is-editing")).toBe(true);
    fireEvent.change(field, { target: { value: "尚未保存的修改" } });
    fireEvent.keyDown(field, { key: "Escape" });
    expect(screen.queryByRole("textbox", { name: "修改消息内容" })).toBeNull();
    expect(screen.getByText("原内容").closest(".bubble")?.classList.contains("is-editing")).toBe(false);
    expect(onRewrite).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "修改消息" }));
    fireEvent.change(screen.getByRole("textbox", { name: "修改消息内容" }), {
      target: { value: "修改后的内容" },
    });
    fireEvent.click(screen.getByRole("button", { name: "发送修改" }));

    await waitFor(() => expect(onRewrite).toHaveBeenCalledWith(
      "user-edit",
      "修改后的内容",
      ["C:\\work\\context.txt"],
    ));
  });

  it("removes an attachment while editing a sent message", async () => {
    const onRewrite = vi.fn().mockResolvedValue(true);
    render(
      <Timeline
        messages={[{
          id: "user-remove-attachment",
          sessionId: "session-1",
          role: "user",
          content: "保留正文",
          attachments: [{ path: "C:\\work\\context.txt", name: "context.txt" }],
          createdAt: "2026-09-08T00:00:00Z",
        }]}
        toolCalls={[]}
        approvals={[]}
        questions={[]}
        plan={[]}
        artifacts={[]}
        queue={[]}
        streamingText=""
        turnProgress={null}
        busy={false}
        onResolveApproval={noop}
        onResolveQuestion={noop}
        onRollback={noop}
        onOpenFile={noop}
        onOpenUrl={noop}
        onSteerQueued={asyncNoop}
        onRemoveQueued={asyncNoop}
        onUpdateQueued={asyncNoop}
        onRewrite={onRewrite}
        onError={noop}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "修改消息" }));
    fireEvent.click(screen.getByRole("button", { name: "移除附件 context.txt" }));
    await waitFor(() =>
      expect(screen.queryByRole("button", { name: "移除附件 context.txt" })).toBeNull(),
    );
    fireEvent.click(screen.getByRole("button", { name: "发送修改" }));

    await waitFor(() => expect(onRewrite).toHaveBeenCalledWith(
      "user-remove-attachment",
      "保留正文",
      [],
    ));
  });

  it("sends an attachment-only message after editing", async () => {
    const onRewrite = vi.fn().mockResolvedValue(true);
    render(
      <Timeline
        messages={[{
          id: "user-attachment-only",
          sessionId: "session-1",
          role: "user",
          content: "删除这段正文",
          attachments: [{ path: "C:\\work\\context.txt", name: "context.txt" }],
          createdAt: "2026-09-08T00:00:00Z",
        }]}
        toolCalls={[]}
        approvals={[]}
        questions={[]}
        plan={[]}
        artifacts={[]}
        queue={[]}
        streamingText=""
        turnProgress={null}
        busy={false}
        onResolveApproval={noop}
        onResolveQuestion={noop}
        onRollback={noop}
        onOpenFile={noop}
        onOpenUrl={noop}
        onSteerQueued={asyncNoop}
        onRemoveQueued={asyncNoop}
        onUpdateQueued={asyncNoop}
        onRewrite={onRewrite}
        onError={noop}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "修改消息" }));
    fireEvent.change(screen.getByRole("textbox", { name: "修改消息内容" }), {
      target: { value: "" },
    });
    const send = screen.getByRole("button", { name: "发送修改" }) as HTMLButtonElement;
    expect(send.disabled).toBe(false);
    fireEvent.click(send);

    await waitFor(() => expect(onRewrite).toHaveBeenCalledWith(
      "user-attachment-only",
      "",
      ["C:\\work\\context.txt"],
    ));
  });

  it("offers attachments, goals, and commands while editing a sent message", async () => {
    Object.defineProperty(window, "__TAURI_INTERNALS__", { configurable: true, value: {} });
    dialog.open.mockResolvedValueOnce("C:\\work\\added.png");
    const onRewrite = vi.fn().mockResolvedValue(true);
    render(
      <Timeline
        client={{ call: vi.fn().mockResolvedValue([]) } as unknown as RpcClient}
        sessionId="session-1"
        workspaceId="workspace-1"
        slashCommands={[{
          id: "review",
          name: "审查修改",
          description: "审查当前修改",
          group: "工作流",
          insertText: "请审查当前修改",
        }]}
        messages={[{
          id: "user-edit-tools",
          sessionId: "session-1",
          role: "user",
          content: "原内容",
          createdAt: "2026-09-08T00:00:00Z",
        }]}
        toolCalls={[]}
        approvals={[]}
        questions={[]}
        plan={[]}
        artifacts={[]}
        queue={[]}
        streamingText=""
        turnProgress={null}
        busy={false}
        onResolveApproval={noop}
        onResolveQuestion={noop}
        onRollback={noop}
        onOpenFile={noop}
        onOpenUrl={noop}
        onSteerQueued={asyncNoop}
        onRemoveQueued={asyncNoop}
        onUpdateQueued={asyncNoop}
        onRewrite={onRewrite}
        onError={noop}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "修改消息" }));
    const more = screen.getByRole("button", { name: "更多输入方式" });
    fireEvent.click(more);
    expect(screen.getByRole("button", { name: "附加文件" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "目标" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "命令与技能" })).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "附加文件" }));
    await waitFor(() => expect(screen.getByRole("button", { name: "移除附件 added.png" })).toBeTruthy());

    fireEvent.click(more);
    fireEvent.click(screen.getByRole("button", { name: "命令与技能" }));
    const editor = screen.getByRole("textbox", { name: "修改消息内容" }) as HTMLTextAreaElement;
    expect(editor.value).toBe("原内容");
    await waitFor(() => {
      expect(editor.getAttribute("aria-expanded")).toBe("true");
      expect(screen.getByRole("listbox", { name: "斜杠菜单" })).toBeTruthy();
    });

    fireEvent.change(screen.getByRole("textbox", { name: "修改消息内容" }), { target: { value: "修改后的目标" } });
    fireEvent.click(more);
    fireEvent.click(screen.getByRole("button", { name: "目标" }));
    fireEvent.click(screen.getByRole("button", { name: "发送修改" }));

    await waitFor(() => expect(onRewrite).toHaveBeenCalledWith(
      "user-edit-tools",
      "修改后的目标",
      ["C:\\work\\added.png"],
      true,
    ));
  });

  it("restores a sent long paste as an editable chip when modifying the message", async () => {
    const document = `# miniQ\n${"正文".repeat(600)}`;
    const instruction = "请简要概括该文档内容。";
    const editedDocument = `${document}\n补充内容`;
    const onRewrite = vi.fn().mockResolvedValue(true);
    render(
      <Timeline
        messages={[{
          id: "user-long-paste",
          sessionId: "session-1",
          role: "user",
          content: `${document}\n${instruction}`,
          createdAt: "2026-09-08T00:00:00Z",
        }]}
        toolCalls={[]}
        approvals={[]}
        questions={[]}
        plan={[]}
        artifacts={[]}
        queue={[]}
        streamingText=""
        turnProgress={null}
        busy={false}
        onResolveApproval={noop}
        onResolveQuestion={noop}
        onRollback={noop}
        onOpenFile={noop}
        onOpenUrl={noop}
        onSteerQueued={asyncNoop}
        onRemoveQueued={asyncNoop}
        onUpdateQueued={asyncNoop}
        onRewrite={onRewrite}
        onError={noop}
      />,
    );

    fireEvent.click(screen.getByRole("button", { name: "修改消息" }));
    expect((screen.getByLabelText("修改消息内容") as HTMLTextAreaElement).value).toBe(instruction);
    fireEvent.click(screen.getByRole("button", { name: /展开粘贴内容 \d+ 字/ }));
    const fullText = screen.getByRole("textbox", { name: "完整文本" }) as HTMLTextAreaElement;
    expect(fullText.value).toBe(document);
    fireEvent.change(fullText, { target: { value: editedDocument } });
    fireEvent.click(screen.getByRole("button", { name: "保存修改" }));
    fireEvent.click(screen.getByRole("button", { name: "发送修改" }));

    await waitFor(() => expect(onRewrite).toHaveBeenCalledWith(
      "user-long-paste",
      `${editedDocument}\n${instruction}`,
      undefined,
    ));
  });

  it("shows attachment names for a queued attachment-only message", () => {
    const html = renderToStaticMarkup(
      <QueueBar
        queue={[{
          id: "queued-1",
          sessionId: "session-1",
          content: "",
          attachments: [
            { path: "C:\\work\\report.pdf", name: "report.pdf" },
            { path: "C:\\work\\notes.txt", name: "notes.txt" },
          ],
          position: 0,
          createdAt: "2026-09-08T00:00:00Z",
        }]}
        onSteer={asyncNoop}
        onRemove={asyncNoop}
        onUpdate={asyncNoop}
      />,
    );

    expect(html).toContain('class="queue-attachment"');
    expect(html).toContain("report.pdf");
    expect(html).toContain("notes.txt");
  });

  it("keeps execution steps in chronological order below the request", () => {
    const messages: Message[] = [
      {
        id: "user-1",
        sessionId: "session-1",
        role: "user",
        content: "检查这个项目",
        createdAt: "2026-09-03T01:00:00Z",
      },
      {
        id: "assistant-1",
        sessionId: "session-1",
        role: "assistant",
        content: "检查完成",
        createdAt: "2026-09-03T01:00:03Z",
      },
    ];
    const toolCalls: ToolCall[] = [
      {
        id: "plan-1",
        sessionId: "session-1",
        toolName: "task_update",
        input: {},
        status: "succeeded",
        createdAt: "2026-09-03T01:00:01Z",
      },
      {
        id: "tool-1",
        sessionId: "session-1",
        toolName: "shell_run",
        input: { command: "npm test" },
        status: "succeeded",
        createdAt: "2026-09-03T01:00:02Z",
      },
    ];
    const html = renderTimeline({
      messages,
      toolCalls,
      plan: [{ content: "验证结果", status: "completed" }],
      turnPlans: [{ anchorMessageId: "user-1", tasks: [{ content: "验证结果", status: "completed" }] }],
    });

    // Completed work is a native disclosure: its body is mounted only after
    // the user opens it. The final answer remains in the static transcript.
    expect(html).toContain("检查这个项目");
    expect(html).toContain("检查完成");
    expect(html).not.toContain("npm test");
    expect(html).not.toContain("已执行 1 项操作");
    expect(html).not.toContain("task_update");
  });

  it("keeps one live status pinned below the transcript even before the first message arrives", () => {
    const html = renderTimeline({ busy: true });
    expect(html).toContain("正在分析并准备下一步");
    expect(html.indexOf('aria-label="当前任务状态"')).toBeGreaterThan(html.indexOf('class="timeline-shell"'));
    expect(html).not.toContain("execution-prelude");
    expect(html).not.toContain("execution-summary");
  });

  it("keeps each turn's plan collapsed inside that turn instead of the bottom", () => {
    const at = (second: number) => `2026-09-03T01:00:0${second}Z`;
    const messages: Message[] = [
      { id: "u1", sessionId: "session-1", role: "user", content: "第一问", createdAt: at(0) },
      { id: "a1", sessionId: "session-1", role: "assistant", content: "第一答", createdAt: at(1) },
      { id: "u2", sessionId: "session-1", role: "user", content: "第二问", createdAt: at(2) },
      { id: "a2", sessionId: "session-1", role: "assistant", content: "第二答", createdAt: at(3) },
    ];
    const turnPlans: TurnPlan[] = [
      { anchorMessageId: "u1", tasks: [
        { content: "旧步骤一", status: "completed" },
        { content: "旧步骤二", status: "in_progress" },
      ] },
      { anchorMessageId: "u2", tasks: [{ content: "新步骤", status: "completed" }] },
    ];
    const html = renderTimeline({ messages, turnPlans });
    const first = html.indexOf("共 2 个任务，已完成 1 个");
    expect(first).toBeLessThan(html.indexOf("第一答"));
    expect(first).toBeLessThan(html.indexOf("第二问"));
    expect(html.indexOf("共 1 个任务，已完成 1 个")).toBeLessThan(html.indexOf("第二答"));
    // Collapsed by default, never spinning for an ended turn.
    expect(html).not.toContain("旧步骤一");
    expect(html).not.toContain("activity-spinner");
    // While the latest turn runs, its plan lives in the composer pill, not the timeline.
    expect(renderTimeline({ messages, turnPlans, busy: true })).not.toContain("共 1 个任务");
  });

  it("shows retries alongside active tools but not for an idle session", () => {
    const turnProgress: TurnProgress = {
      phase: "waiting_retry",
      modelStep: 2,
      startedAt: new Date().toISOString(),
      retry: { attempt: 1, maxAttempts: 4, delayMs: 60000 },
    };
    const toolCalls: ToolCall[] = [{
      id: "background-tool", sessionId: "session-1", toolName: "agent_run",
      input: {}, status: "running", createdAt: new Date().toISOString(),
    }];
    expect(renderTimeline({ busy: true, toolCalls, turnProgress })).toContain("自动重试 1/4");
    expect(renderTimeline({ busy: false, toolCalls, turnProgress })).not.toContain("自动重试");
  });

  it("keeps the real model phase visible after earlier streamed text", () => {
    const html = renderTimeline({
      busy: true,
      streamingText: "已经完成前一阶段。",
      turnProgress: {
        phase: "requesting_model",
        modelStep: 4,
        startedAt: new Date().toISOString(),
      },
    });

    expect(html).toContain("已经完成前一阶段。");
    expect(html).toContain("正在将执行结果交给模型");
    expect(html).not.toContain("第 4 轮");
    expect(html).not.toContain("type-cursor");
  });

  it("renders native question headings, option details, and multi-select controls", () => {
    const html = renderTimeline({
      questions: [
        {
          id: "question-1",
          sessionId: "session-1",
          toolCallId: "tool-1",
          prompt: "选择要检查的平台",
          header: "平台",
          options: ["macOS", "Windows"],
          optionDescriptions: {
            macOS: "检查 Apple Silicon",
            Windows: "检查 x64 安装包",
          },
          multiSelect: true,
          createdAt: "2026-09-04T01:00:00Z",
        },
      ],
    });

    expect(html).toContain("平台");
    expect(html).toContain("检查 Apple Silicon");
    expect(html).toContain("检查 x64 安装包");
    expect(html).toContain("确认回答");
    expect(html).toContain('type="checkbox"');
  });

  it("renders actions for a pending tool approval", () => {
    const html = renderTimeline({
      busy: true,
      approvals: [
        {
          approval: {
            id: "approval-1",
            sessionId: "session-1",
            toolCallId: "tool-1",
            riskLevel: "high",
            status: "pending",
            reason: "trusted Node plugin executes with the current user account",
            createdAt: "2026-09-03T01:00:02Z",
          },
          toolName: "dev.miniq.text-utils.transform",
          input: { text: "Hello, miniQ!", mode: "uppercase" },
        },
      ],
    });

    expect(html).toContain("dev.miniq.text-utils.transform");
    expect(html).toContain("允许一次");
    expect(html).toContain("本会话允许");
    expect(html).toContain("总是允许");
    expect(html).toContain("拒绝");
  });

  it("loads earlier history automatically when the conversation reaches the top", () => {
    const onLoadOlder = vi.fn().mockResolvedValue(undefined);
    const { container } = render(
      <Timeline
        sessionId="session-1"
        messages={[{
          id: "latest",
          sessionId: "session-1",
          role: "assistant",
          content: "最新消息",
          createdAt: "2026-09-08T00:00:00Z",
        }]}
        toolCalls={[]}
        historyCursor={{ at: "2026-09-08T00:00:00Z", id: "latest" }}
        loadingOlder={false}
        onLoadOlder={onLoadOlder}
        approvals={[]}
        questions={[]}
        plan={[]}
        artifacts={[]}
        queue={[]}
        streamingText=""
        turnProgress={null}
        busy={false}
        onResolveApproval={noop}
        onResolveQuestion={noop}
        onRollback={noop}
        onOpenFile={noop}
        onOpenUrl={noop}
        onSteerQueued={asyncNoop}
        onRemoveQueued={asyncNoop}
        onUpdateQueued={asyncNoop}
        onRewrite={async () => true}
        onError={noop}
      />,
    );

    const timeline = container.querySelector(".timeline");
    expect(timeline).toBeTruthy();
    Object.defineProperties(timeline!, { scrollHeight: { value: 2000 }, clientHeight: { value: 300 } });
    fireEvent.scroll(timeline!, { target: { scrollTop: 0 } });
    expect(onLoadOlder).toHaveBeenCalledOnce();
  });
});
