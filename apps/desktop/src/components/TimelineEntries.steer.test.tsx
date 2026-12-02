// @vitest-environment jsdom
import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { savePastedFile } from "../localFiles";
import type { LocalFileTarget } from "../localFiles";
import type { Message, ToolCall } from "../types";
import { groupTimelineTurns } from "../timelineTurns";
import { createTimelineItems, groupTimeline } from "../timelineModel";

vi.mock("../localFiles", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../localFiles")>()),
  savePastedFile: vi.fn(async () => "C:\\cache\\pasted.png"),
}));

vi.mock("./Md", () => ({
  Md: (props: { children: string }) => <div>{props.children}</div>,
}));

vi.mock("./MessageAttachmentPreview", () => ({
  MessageAttachmentPreview: ({
    attachment,
    onOpenFile,
  }: {
    attachment: { path: string; name: string };
    onOpenFile?: (target: LocalFileTarget) => void;
  }) =>
    onOpenFile ? (
      <button
        onClick={() =>
          onOpenFile({ path: attachment.path, line: null, column: null })
        }
      >
        {attachment.name}
      </button>
    ) : (
      <span>{attachment.name}</span>
    ),
}));

const { Timeline } = await import("./Timeline");

afterEach(cleanup);

const noop = () => undefined;
const asyncNoop = async () => undefined;
const none: never[] = [];

function message(
  id: string,
  role: Message["role"],
  minute: number,
  extra: Partial<Message> = {},
): Message {
  return {
    id,
    sessionId: "s",
    role,
    content: `${role} ${id}`,
    createdAt: `2026-01-01T00:0${minute}:00Z`,
    ...extra,
  };
}

const tool = (id: string, minute: number): ToolCall => ({
  id,
  sessionId: "s",
  toolName: "shell",
  input: {},
  output: "ok",
  status: "succeeded",
  createdAt: `2026-01-01T00:0${minute}:30Z`,
  completedAt: `2026-01-01T00:0${minute}:40Z`,
});

const steeredMessages = [
  message("u1", "user", 1),
  message("u2", "user", 3, {
    content: "改用 pnpm",
    steered: true,
    attachments: [
      { path: "/tmp/guide.png", name: "guide.png", mimeType: "image/png" },
    ],
  }),
  message("a2", "assistant", 5),
];
const steeredTools = [tool("t1", 2), tool("t2", 4)];

function view(props: {
  busy: boolean;
  messages: Message[];
  toolCalls?: ToolCall[];
  onRewrite?: (
    messageId: string,
    content: string,
    attachments?: string[],
    asGoal?: boolean,
  ) => Promise<boolean>;
  onStopTurn?: () => Promise<void>;
  onOpenAttachment?: (target: LocalFileTarget) => void;
}) {
  return (
    <Timeline
      messages={props.messages}
      toolCalls={props.toolCalls ?? none}
      approvals={none}
      questions={none}
      plan={none}
      artifacts={none}
      queue={none}
      streamingText=""
      turnProgress={null}
      busy={props.busy}
      onResolveApproval={noop}
      onResolveQuestion={noop}
      onRollback={noop}
      onOpenFile={noop}
      onOpenAttachment={props.onOpenAttachment}
      onOpenUrl={noop}
      onSteerQueued={asyncNoop}
      onRemoveQueued={asyncNoop}
      onUpdateQueued={asyncNoop}
      onRewrite={props.onRewrite ?? (async () => true)}
      onStopTurn={props.onStopTurn}
      onError={noop}
    />
  );
}

it("keeps a steered message inside the turn it interrupted", () => {
  const groups = groupTimeline(
    createTimelineItems(steeredMessages, steeredTools),
  );
  const turns = groupTimelineTurns(groups);
  expect(turns).toHaveLength(1);
  expect(turns[0].userMessageId).toBe("u1");
});

it("renders a steered message as an inline steer note in the process flow", async () => {
  const onOpenAttachment = vi.fn();
  const { container } = render(
    view({
      busy: false,
      messages: steeredMessages,
      toolCalls: steeredTools,
      onOpenAttachment,
    }),
  );
  expect(container.querySelectorAll(".timeline-turn")).toHaveLength(1);
  expect(container.querySelector("[data-execution-fold]")).toBeNull();
  const note = container.querySelector(".steer-note");
  // Steer notes are process content and stay unmounted with the closed
  // CompletedProcess disclosure, just like tool details.
  expect(note).toBeNull();
  fireEvent.click(container.querySelector(".completed-process summary")!);
  await waitFor(() =>
    expect(container.querySelector(".steer-note")).not.toBeNull(),
  );
  expect(container.querySelector(".steer-note-label")?.textContent).toBe(
    "引导：",
  );
  expect(screen.getByText("改用 pnpm")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "guide.png" }));
  expect(onOpenAttachment).toHaveBeenCalledWith({
    path: "/tmp/guide.png",
    line: null,
    column: null,
  });
  expect(container.querySelector('[data-user-message-id="u2"]')).toBeNull();
});

const plainMessages = [message("u1", "user", 1), message("a1", "assistant", 2)];

it("confirms, stops the running turn, then rewrites an edited message", async () => {
  const order: string[] = [];
  const onStopTurn = vi.fn(async () => {
    order.push("stop");
  });
  const onRewrite = vi.fn(async () => {
    order.push("rewrite");
    return true;
  });
  render(view({ busy: true, messages: plainMessages, onRewrite, onStopTurn }));
  const edit = screen.getByRole("button", {
    name: "修改消息",
  }) as HTMLButtonElement;
  expect(edit.disabled).toBe(false);
  fireEvent.click(edit);
  fireEvent.change(screen.getByLabelText("修改消息内容"), {
    target: { value: "new question" },
  });
  fireEvent.click(screen.getByRole("button", { name: "发送修改" }));
  expect(screen.getByRole("alertdialog")).toBeTruthy();
  expect(onStopTurn).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "停止并继续" }));
  await waitFor(() => expect(order).toEqual(["stop", "rewrite"]));
  expect(onRewrite).toHaveBeenCalledWith("u1", "new question", undefined);
});

it("keeps removed attachments out of a confirmed edit while a turn is active", async () => {
  const onStopTurn = vi.fn(async () => undefined);
  const onRewrite = vi.fn(async () => true);
  const messages = plainMessages.map((message) => message.id === "u1" ? {
    ...message,
    attachments: [{ path: "/work/context.txt", name: "context.txt" }],
  } : message);
  render(view({ busy: true, messages, onRewrite, onStopTurn }));

  fireEvent.click(screen.getByRole("button", { name: "修改消息" }));
  fireEvent.click(screen.getByRole("button", { name: "移除附件 context.txt" }));
  fireEvent.click(screen.getByRole("button", { name: "发送修改" }));
  fireEvent.click(screen.getByRole("button", { name: "停止并继续" }));

  await waitFor(() => expect(onRewrite).toHaveBeenCalledWith("u1", "user u1", []));
  expect(onStopTurn).toHaveBeenCalledTimes(1);
});

it("pastes an image into a sent-message edit and rewrites with the attachment", async () => {
  const onRewrite = vi.fn(async () => true);
  render(view({ busy: false, messages: plainMessages, onRewrite }));

  fireEvent.click(screen.getByRole("button", { name: "修改消息" }));
  const editor = screen.getByLabelText("修改消息内容");
  const image = new File(["png"], "pasted.png", { type: "image/png" });
  const pasteAccepted = fireEvent.paste(editor, {
    clipboardData: {
      items: [{ kind: "file", getAsFile: () => image }],
      files: [],
    },
  });

  expect(pasteAccepted).toBe(false);
  await screen.findByRole("button", { name: "移除附件 pasted.png" });
  fireEvent.click(screen.getByRole("button", { name: "发送修改" }));
  await waitFor(() =>
    expect(onRewrite).toHaveBeenCalledWith("u1", "user u1", ["C:\\cache\\pasted.png"]),
  );
});

it("waits for a pasted attachment to be saved before rewriting", async () => {
  let finishSaving!: (path: string) => void;
  vi.mocked(savePastedFile).mockImplementationOnce(() =>
    new Promise((resolve) => {
      finishSaving = resolve;
    }),
  );
  const onRewrite = vi.fn(async () => true);
  render(view({ busy: false, messages: plainMessages, onRewrite }));

  fireEvent.click(screen.getByRole("button", { name: "修改消息" }));
  fireEvent.paste(screen.getByLabelText("修改消息内容"), {
    clipboardData: {
      items: [{
        kind: "file",
        getAsFile: () => new File(["png"], "slow.png", { type: "image/png" }),
      }],
      files: [],
    },
  });

  const send = screen.getByRole<HTMLButtonElement>("button", { name: "发送修改" });
  expect(send.disabled).toBe(true);
  fireEvent.keyDown(screen.getByLabelText("修改消息内容"), { key: "Enter", ctrlKey: true });
  expect(onRewrite).not.toHaveBeenCalled();
  finishSaving("C:\\cache\\slow.png");
  await screen.findByRole("button", { name: "移除附件 slow.png" });
  expect(send.disabled).toBe(false);
});

it("leaves text-only paste to the sent-message editor", () => {
  render(view({ busy: false, messages: plainMessages }));
  fireEvent.click(screen.getByRole("button", { name: "修改消息" }));

  expect(fireEvent.paste(screen.getByLabelText("修改消息内容"), {
    clipboardData: { items: [], files: [] },
  })).toBe(true);
});

it("keeps the goal choice in a confirmed edit while a turn is active", async () => {
  const onStopTurn = vi.fn(async () => undefined);
  const onRewrite = vi.fn(async () => true);
  render(view({ busy: true, messages: plainMessages, onRewrite, onStopTurn }));

  fireEvent.click(screen.getByRole("button", { name: "修改消息" }));
  fireEvent.click(screen.getByRole("button", { name: "更多输入方式" }));
  fireEvent.click(screen.getByRole("button", { name: "目标" }));
  fireEvent.click(screen.getByRole("button", { name: "发送修改" }));
  fireEvent.click(screen.getByRole("button", { name: "停止并继续" }));

  await waitFor(() =>
    expect(onRewrite).toHaveBeenCalledWith("u1", "user u1", undefined, true),
  );
  expect(onStopTurn).toHaveBeenCalledTimes(1);
});

it("cancelling the confirmation neither stops nor rewrites", () => {
  const onStopTurn = vi.fn(asyncNoop);
  const onRewrite = vi.fn(async () => true);
  render(view({ busy: true, messages: plainMessages, onRewrite, onStopTurn }));
  fireEvent.click(screen.getByRole("button", { name: "修改消息" }));
  fireEvent.change(screen.getByLabelText("修改消息内容"), {
    target: { value: "new question" },
  });
  fireEvent.click(screen.getByRole("button", { name: "发送修改" }));
  fireEvent.click(screen.getByRole("button", { name: "取消" }));
  expect(onStopTurn).not.toHaveBeenCalled();
  expect(onRewrite).not.toHaveBeenCalled();
});

it("hides actions on the in-progress reply, even if it is persisted", () => {
  render(view({ busy: true, messages: plainMessages }));
  const reply = screen.getByText("assistant a1").closest(".message-entry")!;
  expect(reply.querySelector(".message-footer")).toBeNull();
  expect(screen.queryByRole("button", { name: "重新生成" })).toBeNull();
});

it("rewrites immediately without confirmation when idle", async () => {
  const onStopTurn = vi.fn(asyncNoop);
  const onRewrite = vi.fn(async () => true);
  render(view({ busy: false, messages: plainMessages, onRewrite, onStopTurn }));
  fireEvent.click(screen.getByRole("button", { name: "重新生成" }));
  await waitFor(() =>
    expect(onRewrite).toHaveBeenCalledWith("u1", "user u1", undefined),
  );
  expect(screen.queryByRole("alertdialog")).toBeNull();
  expect(onStopTurn).not.toHaveBeenCalled();
});
