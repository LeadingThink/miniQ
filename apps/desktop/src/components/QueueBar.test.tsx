// @vitest-environment jsdom
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { QueuedMessage } from "../types";
import { QueueBar } from "./QueueBar";

vi.mock("../localFiles", () => ({
  savePastedFile: vi.fn(async () => "C:\\cache\\pasted.png"),
}));

vi.mock("./MessageAttachmentPreview", () => ({
  MessageAttachmentPreview: ({
    attachment,
  }: {
    attachment: { name: string };
  }) => <span>{attachment.name}</span>,
}));

afterEach(cleanup);
const item: QueuedMessage = {
  id: "q1",
  sessionId: "s1",
  content: "原来的消息",
  position: 1,
  createdAt: "2026-09-10",
  attachments: [{ name: "说明.pdf", path: "/workspace/说明.pdf" }],
};
const callbacks = () => ({
  onUpdate: vi.fn(async () => {}),
  onRemove: vi.fn(async () => {}),
  onSteer: vi.fn(async () => {}),
  onMove: vi.fn(async () => {}),
});
function edit(content: string) {
  fireEvent.click(screen.getByRole("button", { name: "编辑第 1 条排队消息" }));
  fireEvent.change(screen.getByRole("textbox"), { target: { value: content } });
}

describe("pending queue editing", () => {
  it("renders nothing while the queue is empty", () => {
    const props = callbacks();
    const view = render(<QueueBar queue={[]} {...props} />);

    expect(view.container.textContent).toBe("");
    expect(screen.queryByLabelText("排队消息")).toBeNull();
  });

  it("hides again once the last queued message is gone", () => {
    const props = callbacks();
    const view = render(<QueueBar queue={[item]} {...props} />);
    expect(screen.getByLabelText("排队消息")).toBeTruthy();

    view.rerender(<QueueBar queue={[]} {...props} />);
    expect(screen.queryByLabelText("排队消息")).toBeNull();
  });

  it("shows the queue count and hides reordering for a single message", () => {
    const props = callbacks();
    render(<QueueBar queue={[item]} {...props} />);

    expect(screen.getByText("排队中 · 1")).toBeTruthy();
    expect(screen.getByText("#1")).toBeTruthy();
    expect(screen.queryByRole("button", { name: /上移/ })).toBeNull();
    expect(screen.queryByRole("button", { name: /下移/ })).toBeNull();
    expect(screen.getByRole("button", { name: "调整方向" })).toBeTruthy();
  });

  it("edits in place, preserves attachments, and saves only once while pending", async () => {
    let finish!: () => void;
    const props = callbacks();
    props.onUpdate.mockImplementation(
      () =>
        new Promise<void>((resolve) => {
          finish = resolve;
        }),
    );
    render(<QueueBar queue={[item]} {...props} />);
    edit("修改后的多行\n完整消息");
    expect(screen.getByLabelText("排队消息附件").textContent).toContain(
      "说明.pdf",
    );
    fireEvent.keyDown(screen.getByRole("textbox"), {
      key: "Enter",
      ctrlKey: true,
    });
    fireEvent.submit(screen.getByRole("form"));
    expect(props.onUpdate).toHaveBeenCalledTimes(1);
    expect(props.onUpdate).toHaveBeenCalledWith(
      item,
      "修改后的多行\n完整消息",
      item.attachments,
    );
    expect(
      screen.getByRole<HTMLButtonElement>("button", { name: "取消" }).disabled,
    ).toBe(true);
    await act(async () => finish());
    expect(screen.queryByRole("textbox")).toBeNull();
    expect(props.onRemove).not.toHaveBeenCalled();
    expect(props.onSteer).not.toHaveBeenCalled();
  });

  it("retains failed drafts for retry without leaking an error to another session", async () => {
    const props = callbacks();
    props.onUpdate.mockRejectedValueOnce(new Error("连接已断开"));
    const view = render(<QueueBar key="s1" queue={[item]} {...props} />);
    edit("不要丢失我");
    fireEvent.click(screen.getByRole("button", { name: "保存" }));
    await screen.findByRole("alert");
    expect(screen.getByRole<HTMLTextAreaElement>("textbox").value).toBe(
      "不要丢失我",
    );
    fireEvent.click(screen.getByRole("button", { name: "保存" }));
    await waitFor(() => expect(screen.queryByRole("textbox")).toBeNull());
    edit("另一个草稿");
    view.rerender(<QueueBar key="s2" queue={[]} {...props} />);
    expect(screen.queryByRole("textbox")).toBeNull();
    expect(screen.queryByRole("alert")).toBeNull();
  });

  it("pastes an image into the editor and saves it with the updated message", async () => {
    const props = callbacks();
    render(<QueueBar queue={[{ ...item, attachments: [] }]} {...props} />);
    fireEvent.click(
      screen.getByRole("button", { name: "编辑第 1 条排队消息" }),
    );
    const image = new File(["png"], "pasted.png", { type: "image/png" });
    fireEvent.paste(screen.getByRole("textbox"), {
      clipboardData: {
        items: [{ kind: "file", getAsFile: () => image }],
        files: [],
      },
    });
    await waitFor(() =>
      expect(
        screen.getByRole<HTMLButtonElement>("button", { name: "保存" }),
      ).toMatchObject({ disabled: false }),
    );
    fireEvent.click(screen.getByRole("button", { name: "保存" }));
    await waitFor(() =>
      expect(props.onUpdate).toHaveBeenCalledWith(
        expect.objectContaining({ attachments: [] }),
        "原来的消息",
        [
          {
            path: "C:\\cache\\pasted.png",
            name: "pasted.png",
            mimeType: "image/png",
          },
        ],
      ),
    );
  });

  it("removes an attachment while editing", async () => {
    const props = callbacks();
    render(<QueueBar queue={[item]} {...props} />);
    edit("保留正文");
    fireEvent.click(screen.getByRole("button", { name: "移除附件 说明.pdf" }));
    fireEvent.click(screen.getByRole("button", { name: "保存" }));
    await waitFor(() =>
      expect(props.onUpdate).toHaveBeenCalledWith(item, "保留正文", []),
    );
  });

  it("keeps the draft when the message starts while being edited", () => {
    const props = callbacks();
    const view = render(<QueueBar queue={[item]} {...props} />);
    edit("任务已经开始也要保留");
    view.rerender(<QueueBar queue={[]} {...props} />);
    expect(screen.getByRole("status").textContent).toContain("已开始执行");
    expect(screen.getByRole<HTMLTextAreaElement>("textbox").value).toBe(
      "任务已经开始也要保留",
    );
    expect(
      screen.getByRole<HTMLButtonElement>("button", { name: "保存" }).disabled,
    ).toBe(true);
    expect(screen.getByRole("button", { name: "复制编辑内容" })).toBeTruthy();
  });

  it("detects a remote edit and requires loading the new baseline explicitly", async () => {
    const props = callbacks();
    const view = render(<QueueBar queue={[item]} {...props} />);
    edit("本地草稿");
    const remote = { ...item, content: "手机修改了" };
    view.rerender(<QueueBar queue={[remote]} {...props} />);
    expect(screen.getByRole<HTMLTextAreaElement>("textbox").value).toBe(
      "本地草稿",
    );
    expect(
      screen.getByRole<HTMLButtonElement>("button", { name: "保存" }).disabled,
    ).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "载入最新内容" }));
    fireEvent.change(screen.getByRole("textbox"), {
      target: { value: "合并后的消息" },
    });
    fireEvent.click(screen.getByRole("button", { name: "保存" }));
    await waitFor(() =>
      expect(props.onUpdate).toHaveBeenCalledWith(
        remote,
        "合并后的消息",
        remote.attachments,
      ),
    );
  });

  it("supports multiline and IME entry; Escape cancels without a mutation", () => {
    const props = callbacks();
    render(<QueueBar queue={[item]} {...props} />);
    edit("中文输入");
    const editor = screen.getByRole("textbox");
    fireEvent.keyDown(editor, { key: "Enter" });
    fireEvent.keyDown(editor, {
      key: "Enter",
      metaKey: true,
      isComposing: true,
    });
    fireEvent.keyDown(editor, { key: "Enter", ctrlKey: true, keyCode: 229 });
    expect(props.onUpdate).not.toHaveBeenCalled();
    fireEvent.keyDown(editor, { key: "Escape" });
    expect(screen.queryByRole("textbox")).toBeNull();
    expect(document.activeElement).toBe(
      screen.getByRole("button", { name: "编辑第 1 条排队消息" }),
    );
  });

  it("rejects blank text without attachments but allows an attachment-only update", () => {
    const props = callbacks();
    const view = render(
      <QueueBar queue={[{ ...item, attachments: [] }]} {...props} />,
    );
    edit("  \n");
    expect(
      screen.getByRole<HTMLButtonElement>("button", { name: "保存" }).disabled,
    ).toBe(true);
    view.unmount();
    render(<QueueBar queue={[item]} {...props} />);
    edit("");
    expect(
      screen.getByRole<HTMLButtonElement>("button", { name: "保存" }).disabled,
    ).toBe(false);
  });

  it("serializes steering/removal and shows action errors next to the queue", async () => {
    let fail!: (cause: Error) => void;
    const props = callbacks();
    props.onRemove.mockImplementation(
      () =>
        new Promise<void>((_, reject) => {
          fail = reject;
        }),
    );
    render(<QueueBar queue={[item]} {...props} />);
    const remove = screen.getByRole("button", { name: "移除第 1 条排队消息" });
    fireEvent.click(remove);
    fireEvent.click(remove);
    fireEvent.click(screen.getByRole("button", { name: "调整方向" }));
    expect(props.onRemove).toHaveBeenCalledTimes(1);
    expect(props.onSteer).not.toHaveBeenCalled();
    await act(async () => fail(new Error("消息已经移除")));
    expect(screen.getByRole("alert").textContent).toBe("消息已经移除");
  });

  it("moves queued messages with boundary buttons and keyboard shortcuts", async () => {
    const props = callbacks();
    const second = { ...item, id: "q2", content: "第二条", position: 2 };
    render(<QueueBar queue={[item, second]} {...props} />);
    expect(screen.getByRole<HTMLButtonElement>("button", { name: "上移第 1 条排队消息" }).disabled).toBe(true);
    expect(screen.getByRole<HTMLButtonElement>("button", { name: "下移第 2 条排队消息" }).disabled).toBe(true);
    fireEvent.click(screen.getByRole("button", { name: "上移第 2 条排队消息" }));
    await waitFor(() => expect(props.onMove).toHaveBeenCalledWith(second, "up"));
    await waitFor(() => expect(screen.getByRole<HTMLButtonElement>("button", { name: "下移第 1 条排队消息" }).disabled).toBe(false));
    fireEvent.keyDown(screen.getByText("原来的消息"), {
      key: "ArrowDown",
      altKey: true,
    });
    await waitFor(() => expect(props.onMove).toHaveBeenCalledWith(item, "down"));
  });
});
