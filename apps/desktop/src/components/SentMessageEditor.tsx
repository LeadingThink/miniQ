import { Clipboard, X } from "lucide-react";
import { useLayoutEffect, useRef, useState, type ClipboardEvent, type KeyboardEvent } from "react";
import { clipboardFiles } from "../clipboardFiles";
import type { ComposerSlashCommand } from "../composerSlash";
import { useComposerSlash } from "../hooks/useComposerSlash";
import { charCount, sentMessageSegments } from "../largePaste";
import { savePastedFile, type LocalFileTarget } from "../localFiles";
import { uploadRemoteFile } from "../remoteTransfer";
import type { RpcClient } from "../rpc";
import { isTauriRuntime } from "../runtime";
import type { MessageAttachment } from "../types";
import { ComposerPlusMenu } from "./ComposerPlusMenu";
import { MessageAttachmentPreview } from "./MessageAttachmentPreview";
import { PasteEditor } from "./PasteEditor";
import { RemotePathDialog } from "./RemotePathDialog";

function resizeEditor(field: HTMLTextAreaElement) {
  const scrollTop = field.scrollTop;
  field.style.height = "auto";
  field.style.height = `${field.scrollHeight}px`;
  field.scrollTop = scrollTop;
}

export function SentMessageEditor(props: {
  content: string;
  attachments: MessageAttachment[];
  client?: RpcClient;
  sessionId?: string;
  workspaceId?: string;
  slashCommands?: ComposerSlashCommand[];
  goalMode: boolean;
  allowGoal?: boolean;
  onChange: (content: string) => void;
  onAddAttachments: (attachments: MessageAttachment[]) => void;
  onAttachingChange: (attaching: boolean) => void;
  onRemoveAttachment: (path: string) => void;
  onToggleGoal: () => void;
  onError: (message: string) => void;
  onOpenAttachment?: (target: LocalFileTarget) => void;
  onKeyDown: (event: KeyboardEvent<HTMLTextAreaElement>) => void;
}) {
  const initial = sentMessageSegments(props.content);
  const initialPaste = initial.find((segment) => segment.kind === "paste");
  const initialText = initial.filter((segment) => segment.kind === "text").map((segment) => segment.text).join("\n");
  const [paste, setPaste] = useState(initialPaste?.text ?? null);
  const [text, setText] = useState(initialPaste ? initialText : props.content);
  const [editingPaste, setEditingPaste] = useState(false);
  const [remotePathOpen, setRemotePathOpen] = useState(false);
  const attachingRef = useRef(false);
  const textareaRef = useRef<HTMLTextAreaElement>(null);
  const remoteHost = props.client?.sshHost || (props.client?.mode === "remote" ? "远程电脑" : null);

  useLayoutEffect(() => {
    if (textareaRef.current) resizeEditor(textareaRef.current);
  }, [text]);

  useLayoutEffect(() => {
    const field = textareaRef.current;
    if (!field || typeof ResizeObserver === "undefined") return;
    let width = field.getBoundingClientRect().width;
    const observer = new ResizeObserver(() => {
      const nextWidth = field.getBoundingClientRect().width;
      // Height changes also notify the observer; only wrapping needs a remeasure.
      if (nextWidth === width) return;
      width = nextWidth;
      resizeEditor(field);
    });
    observer.observe(field);
    return () => observer.disconnect();
  }, []);

  const update = (nextPaste: string | null, nextText: string) => {
    setPaste(nextPaste);
    setText(nextText);
    props.onChange([nextPaste, nextText].filter(Boolean).join("\n"));
  };

  const slash = useComposerSlash({
    draft: text,
    scope: `edit:${props.sessionId ?? ""}`,
    workspaceId: props.workspaceId,
    client: props.client,
    commands: props.slashCommands,
    inputRef: textareaRef,
    setDraft: (value) => update(paste, value),
    onPick: async (command) => {
      const replacement = command.insertText ?? "";
      update(paste, replacement);
      await command.onSelect?.();
      requestAnimationFrame(() => textareaRef.current?.focus());
    },
  });

  const pickFiles = async () => {
    try {
      const { open } = await import("@tauri-apps/plugin-dialog");
      const selected = await open({ multiple: true, title: "附加文件" });
      const paths = Array.isArray(selected) ? selected : typeof selected === "string" ? [selected] : [];
      props.onAddAttachments(paths.map((path) => ({
        path,
        name: path.split(/[\\/]/).pop() || path,
      })));
    } catch (cause) {
      props.onError(`无法选择附件: ${cause instanceof Error ? cause.message : String(cause)}`);
    }
  };

  const pasteFiles = async (files: File[]) => {
    if (files.length === 0 || attachingRef.current) return;
    attachingRef.current = true;
    props.onAttachingChange(true);
    try {
      const attachments = await Promise.all(files.map(async (file) => {
        const path = remoteHost && props.client && props.sessionId
          ? (await uploadRemoteFile(props.client, { sessionId: props.sessionId }, file)).path
          : await savePastedFile(file);
        return {
          path,
          name: file.name || path.split(/[\\/]/).pop() || path,
          ...(file.type ? { mimeType: file.type } : {}),
        };
      }));
      props.onAddAttachments(attachments);
    } catch (cause) {
      props.onError(`无法粘贴文件: ${cause instanceof Error ? cause.message : String(cause)}`);
    } finally {
      attachingRef.current = false;
      props.onAttachingChange(false);
    }
  };

  const handlePaste = (event: ClipboardEvent<HTMLTextAreaElement>) => {
    const files = clipboardFiles(event.clipboardData);
    if (files.length === 0) return;
    event.preventDefault();
    void pasteFiles(files);
  };

  const controls = (
    <div className="message-edit-controls">
      <ComposerPlusMenu
        canAttach={isTauriRuntime() || Boolean(remoteHost)}
        remoteAttachment={Boolean(remoteHost)}
        goalMode={props.goalMode}
        allowGoal={props.allowGoal}
        disabled={slash.pending}
        onAttach={() => {
          if (remoteHost) setRemotePathOpen(true);
          else void pickFiles();
        }}
        onToggleGoal={() => {
          props.onToggleGoal();
          requestAnimationFrame(() => textareaRef.current?.focus());
        }}
        onCommands={() => {
          slash.openMenu();
          requestAnimationFrame(() => textareaRef.current?.focus());
        }}
      />
      {remotePathOpen && remoteHost && (
        <RemotePathDialog
          host={remoteHost}
          purpose="attachment"
          onSubmit={async (path) => props.onAddAttachments([{
            path,
            name: path.split(/[\\/]/).pop() || path,
          }])}
          onClose={() => setRemotePathOpen(false)}
        />
      )}
      {props.goalMode && <span className="composer-goal-prefix">目标</span>}
    </div>
  );

  const attachments = props.attachments.length > 0 && (
    <div
      className="message-attachments message-edit-attachments"
      aria-label={`编辑消息附件，共 ${props.attachments.length} 个`}
    >
      {props.attachments.map((attachment) => (
        <span className="message-edit-attachment" key={attachment.path}>
          <MessageAttachmentPreview
            attachment={attachment}
            onOpenFile={props.onOpenAttachment}
          />
          <button
            type="button"
            className="attach-remove"
            aria-label={`移除附件 ${attachment.name}`}
            title={`移除附件 ${attachment.name}`}
            onClick={() => props.onRemoveAttachment(attachment.path)}
          >
            <X size={11} aria-hidden="true" />
          </button>
        </span>
      ))}
    </div>
  );

  const label = paste === null ? null : `粘贴内容 ${charCount(paste)} 字`;
  return (
    <div className="message-edit-host" data-slash-host="true">
      {attachments}
      {slash.menu}
      <div className="message-edit-composer">
        {paste !== null && label && (
          <span className="paste-chip" title={`点击展开${label}`}>
            <button
              type="button"
              className="paste-chip-open"
              aria-label={`展开${label}`}
              aria-haspopup="dialog"
              onClick={() => setEditingPaste(true)}
            >
              <Clipboard size={12} aria-hidden="true" />
              <span className="paste-chip-label">{label}</span>
            </button>
            <button
              type="button"
              className="paste-chip-remove"
              aria-label={`移除${label}`}
              onClick={() => update(null, text)}
            >
              ×
            </button>
          </span>
        )}
        <textarea
          ref={textareaRef}
          {...slash.inputAttributes}
          className="message-edit-input"
          aria-label="修改消息内容"
          value={text}
          autoFocus
          rows={6}
          onChange={(event) => update(paste, event.target.value)}
          onPaste={handlePaste}
          onKeyDown={(event) => {
            if (!slash.onKeyDown(event)) props.onKeyDown(event);
          }}
        />
      </div>
      {controls}
      {editingPaste && paste !== null && (
        <PasteEditor
          paste={{ placeholder: "", text: paste }}
          readOnly={false}
          onClose={() => setEditingPaste(false)}
          onSave={(nextPaste) => {
            update(nextPaste, text);
            setEditingPaste(false);
          }}
        />
      )}
    </div>
  );
}
