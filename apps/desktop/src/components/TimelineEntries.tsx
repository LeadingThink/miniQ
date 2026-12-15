import {
  Check,
  GitBranch,
  LoaderCircle,
  Pencil,
  RefreshCw,
  ScanSearch,
  Target,
  X,
} from "lucide-react";
import {
  Fragment,
  useCallback,
  useContext,
  useEffect,
  useImperativeHandle,
  useMemo,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import type {
  AnchoredTurnTiming,
  Artifact,
  Message,
  MessageAttachment,
  ProcessSummary,
  Question,
  SessionGoal,
  TurnPlan,
  TurnProgress,
} from "../types";
import type { RpcClient } from "../rpc";
import type { TimelineGroup } from "../timelineModel";
import type { TimelineProps } from "./Timeline";
import { ArtifactDelivery } from "./ArtifactDelivery";
import { QuestionCard } from "./QuestionCard";
import { Md } from "./Md";
import { DeepThinking } from "./DeepThinking";
import { TurnPlanSummary } from "./ExecutionActivity";
import { TurnActivityTail } from "./TurnActivityTail";
import { CompletedProcess } from "./CompletedProcess";
import { ToolSegment } from "./ToolSegment";
import { CopyButton } from "./CopyButton";
import { TooltipButton } from "./ui/TooltipButton";
import { ImageCopyButton } from "./ImageCopyButton";
import { SpeakButton } from "./SpeakButton";
import { useVoiceCapabilities } from "../voiceCapabilities";
import { MessageTime, ConversationTimeSeparator } from "./MessageTime";
import { timelineGroupKey, timelineTurnPlanEnds } from "../timelineTiming";
import { compareTimestamps } from "../timelineModel";
import { foldRecords, useProcessRecords } from "../processRecords";
import { errorMessage } from "../errorMessage";
import { canSendComposer } from "../composerInput";
import {
  completedTurnContent,
  groupTimelineTurns,
  liveTurnContent,
  recordCount,
  searchRecordKeys,
  turnProcessKey,
  turnSeparators,
  turnSettled,
} from "../timelineTurns";
import { WINDOW_MIN_TURNS } from "../timelineWindow";
import { useTurnWindow } from "../hooks/useTurnWindow";
import { MessageAttachmentPreview } from "./MessageAttachmentPreview";
import { TimelineTurnFrame } from "./TimelineTurnFrame";
import { ReplyUsageControl } from "./ReplyUsageControl";
import { useReplyUsage } from "../hooks/useReplyUsage";
import { TurnChangesCard } from "./TurnChangesCard";
import { replyFileArtifacts } from "../replyFiles";
import { resolveWorkspacePath } from "../localFiles";
import { fileTypeInfo } from "../fileTypes";
import { turnHasFileWrites } from "../turnChanges";
import { ConfirmDialog } from "./ui/Dialog";
import { SessionReviewPanel } from "./SessionReviewDialog";
import { InterimReply } from "./InterimReply";
import { SentMessageContent } from "./SentMessageContent";
import { SentMessageEditor } from "./SentMessageEditor";
import { MarkdownLocalFilesContext } from "../markdownPolicy";
import { interactiveChartScope } from "../interactiveChartArtifacts";
import { markdownImages } from "../markdownFileLinks";
import { selectTurnImagePreview, type TurnImagePreview } from "../turnImagePreview";
import type { ComposerSlashCommand } from "../composerSlash";

/** An edit or regenerate that waits for the user to confirm stopping the run. */
interface PendingRewrite {
  kind: "edit" | "regenerate";
  message: Message;
  content: string;
  attachments?: string[];
  asGoal?: boolean;
}

function showReplyUsage(message: Message, running?: ReadonlySet<string> | null) {
  return message.role === "assistant" && !running?.has(message.id) && (
    message.assistantKind === undefined || message.assistantKind === "final" || message.assistantKind === "interrupted"
  );
}

/** Lets the conversation mount a windowed-out turn before revealing a record. */
export interface TimelineWindowHandle {
  /** Returns true when the record's turn was not mounted; it is after the next commit. */
  mountRecord: (recordKey: string) => boolean;
  /** Open the fold of the turn that held this record at `at` and load its
   * records until the record appears. False when no unloaded fold can hold it. */
  locateRecord: (recordKey: string, at: string) => boolean;
}

export function findGoalMessageId(
  messages: Message[],
  goal?: SessionGoal | null,
): string | null {
  if (!goal) return null;
  return (
    [...messages]
      .reverse()
      .find(
    (message) =>
          message.role === "user" &&
          message.content.trim() === goal.goal.trim(),
      )?.id ?? null
  );
}

/** Records a running turn folds behind "上 N 条消息": all it holds except the latest activity. */
function earlierCount(
  live: { earlier: TimelineGroup[]; recent: TimelineGroup[] },
  stats?: ProcessSummary,
): number {
  if (!stats) return recordCount(live.earlier);
  const loaded = recordCount(live.earlier) + recordCount(live.recent);
  return Math.max(
    0,
    Math.max(stats.recordCount, loaded) - recordCount(live.recent),
  );
}

export function TimelineEntries(props: {
  client?: RpcClient;
  sessionId?: string | null;
  artifacts?: readonly Artifact[];
  items: TimelineGroup[];
  messages: Message[];
  goal?: SessionGoal | null;
  expandGroups: boolean;
  onError: TimelineProps["onError"];
  questions: Question[];
  turnPlans?: TurnPlan[];
  streamingText: string;
  streamingReasoning?: string;
  latestTurnTiming?: AnchoredTurnTiming | null;
  status?: ReactNode;
  showActivity?: boolean;
  progress?: TurnProgress | null;
  busy: boolean;
  /** Side chats reuse this transcript without main-session editing or fork actions. */
  compact?: boolean;
  onResolveQuestion: TimelineProps["onResolveQuestion"];
  onRollback: TimelineProps["onRollback"];
  onOpenFile: TimelineProps["onOpenFile"];
  onOpenAttachment?: TimelineProps["onOpenAttachment"];
  onOpenUrl: TimelineProps["onOpenUrl"];
  onRewrite: TimelineProps["onRewrite"];
  renderMessageSupplement?: TimelineProps["renderMessageSupplement"];
  onFork?: TimelineProps["onFork"];
  onStopTurn?: TimelineProps["onStopTurn"];
  workspacePath?: string | null;
  workspacePaths?: readonly string[];
  workspaceId?: string;
  slashCommands?: ComposerSlashCommand[];
  /** The scrolling transcript; enables windowing of long conversations. */
  scrollRef?: RefObject<HTMLDivElement | null>;
  windowHandle?: RefObject<TimelineWindowHandle | null>;
  /** A fold finished loading for `locateRecord`, whether or not the record was found. */
  onLocated?: () => void;
}) {
  const allowLocalFiles = useContext(MarkdownLocalFilesContext);
  const [pendingRewrite, setPendingRewrite] = useState<PendingRewrite | null>(
    null,
  );
  const [reviewTarget, setReviewTarget] = useState<{
    sessionId: string;
    messageId: string;
  } | null>(null);
  const sessionId = props.messages[0]?.sessionId;
  const htmlScope = useMemo(
    () => interactiveChartScope(props.client, props.sessionId, props.artifacts),
    [props.client, props.sessionId, props.artifacts],
  );
  const [editingMessageId, setEditingMessageId] = useState<string | null>(null);
  const voiceCapabilities = useVoiceCapabilities(props.client);
  const processes = useProcessRecords();
  const [locateFold, setLocateFold] = useState<{
    key: string;
    recordKey: string;
  } | null>(null);
  const [draft, setDraft] = useState("");
  const [editingAttachments, setEditingAttachments] = useState<MessageAttachment[]>([]);
  const [editingAttachmentsPending, setEditingAttachmentsPending] = useState(false);
  const [editingAsGoal, setEditingAsGoal] = useState(false);
  const [saving, setSaving] = useState(false);
  const [forkingMessageId, setForkingMessageId] = useState<string | null>(null);
  const turnPlanEnds = useMemo(
    () => timelineTurnPlanEnds(props.items, props.turnPlans ?? []),
    [props.items, props.turnPlans],
  );
  // The running turn's plan lives in the composer pill; it joins the timeline once the turn ends.
  const runningAnchor = props.busy
    ? [...props.messages].reverse().find((message) => message.role === "user")
        ?.id
    : undefined;
  // Completed turns can be forked while a run is active. The backend copies
  // only durable history, so only replies in the running turn stay locked.
  const runningTurnMessageIds = useMemo(() => {
    if (!props.busy) return null;
    let start = props.messages.length - 1;
    while (
      start >= 0 &&
      (props.messages[start].role !== "user" || props.messages[start].steered)
    )
      start -= 1;
    return new Set(
      start < 0 ? [] : props.messages.slice(start).map((message) => message.id),
    );
  }, [props.busy, props.messages]);
  const goalMessageId = useMemo(
    () => findGoalMessageId(props.messages, props.goal),
    [props.goal, props.messages],
  );

  const startEditing = (message: Message) => {
    setEditingMessageId(message.id);
    setDraft(message.content);
    setEditingAttachments(message.attachments ?? []);
    setEditingAttachmentsPending(false);
    setEditingAsGoal(false);
  };
  const cancelEditing = () => {
    setEditingMessageId(null);
    setDraft("");
    setEditingAttachments([]);
    setEditingAttachmentsPending(false);
    setEditingAsGoal(false);
  };
  // Rewriting while a turn runs first stops it; the daemon waits for the
  // stopped turn to release the session before replacing history.
  const rewrite = async (
    { kind, message, content, attachments, asGoal }: PendingRewrite,
    stopFirst: boolean,
  ) => {
    setSaving(true);
    try {
      if (stopFirst) await props.onStopTurn?.();
      const sent = asGoal
        ? await props.onRewrite?.(message.id, content, attachments, true)
        : await props.onRewrite?.(message.id, content, attachments);
      if (sent && kind === "edit") cancelEditing();
    } catch (cause) {
      props.onError(
        `${kind === "edit" ? "重新发送消息" : "重新生成回复"}失败: ${String(cause)}`,
      );
    } finally {
      setSaving(false);
    }
  };
  const requestRewrite = async (request: PendingRewrite) => {
    if (props.busy) setPendingRewrite(request);
    else await rewrite(request, false);
  };
  const saveMessage = async (message: Message) => {
    const content = draft.trim();
    const attachments = message.attachments === undefined && editingAttachments.length === 0
      ? undefined
      : editingAttachments.map((attachment) => attachment.path);
    if (!canSendComposer(content, attachments ?? []) || saving || editingAttachmentsPending) return;
    await requestRewrite({
      kind: "edit",
      message,
      content,
      attachments,
      asGoal: editingAsGoal || undefined,
    });
  };
  const regenerateMessage = async (message: Message) => {
    const messageIndex = props.messages.findIndex(
      (candidate) => candidate.id === message.id,
    );
    let userMessage: Message | undefined;
    for (let index = messageIndex - 1; index >= 0; index -= 1) {
      if (props.messages[index].role === "user") {
        userMessage = props.messages[index];
        break;
      }
    }
    if (!userMessage) {
      props.onError("找不到这条回复对应的用户消息");
      return;
    }
    await regenerateUserMessage(userMessage);
  };
  const regenerateUserMessage = async (userMessage: Message) => {
    await requestRewrite({
      kind: "regenerate",
      message: userMessage,
      content: userMessage.content,
      attachments: userMessage.attachments?.map((attachment) => attachment.path),
    });
  };

  const live = useRef({
    props,
    startEditing,
    cancelEditing,
    saveMessage,
    regenerateMessage,
    regenerateUserMessage,
  });
  live.current = {
    props,
    startEditing,
    cancelEditing,
    saveMessage,
    regenerateMessage,
    regenerateUserMessage,
  };
  const bridge = useMemo(
    () => ({
      openFile: (
        target: Parameters<NonNullable<TimelineProps["onOpenFile"]>>[0],
      ) => live.current.props.onOpenFile(target),
    openUrl: (url: string) => live.current.props.onOpenUrl(url),
    reportError: (message: string) => live.current.props.onError(message),
    rollback: ((...args: Parameters<TimelineProps["onRollback"]>) =>
      live.current.props.onRollback(...args)) as TimelineProps["onRollback"],
    startEditing: (message: Message) => live.current.startEditing(message),
    cancelEditing: () => live.current.cancelEditing(),
    saveMessage: (message: Message) => live.current.saveMessage(message),
      regenerateMessage: (message: Message) =>
        live.current.regenerateMessage(message),
      regenerateUserMessage: (message: Message) =>
        live.current.regenerateUserMessage(message),
    fork: (messageId: string) => {
      setForkingMessageId(messageId);
        return Promise.resolve(live.current.props.onFork?.(messageId)).finally(
          () => setForkingMessageId(null),
        );
    },
    }),
    [],
  );
  const hasFork = Boolean(props.onFork);
  const hasRewrite = Boolean(props.onRewrite);
  const canSpeak = voiceCapabilities.capabilities.speak;
  // Streaming tokens only change the live tail. Keeping each turn's content
  // element identity stable lets React skip every completed message on each
  // token instead of re-rendering the whole conversation.
  const turns = useMemo(
    () => groupTimelineTurns(props.items, props.latestTurnTiming),
    [props.items, props.latestTurnTiming],
  );
  const turnKeys = useMemo(() => turns.map((turn) => turn.key), [turns]);
  const separators = useMemo(() => turnSeparators(turns), [turns]);
  const listRef = useRef<HTMLDivElement>(null);
  const turnWindow = useTurnWindow({
    scrollRef: props.scrollRef,
    listRef,
    keys: turnKeys,
    // Search and filter results are short and stepped through element by element.
    enabled: !props.compact && !props.expandGroups && turns.length >= WINDOW_MIN_TURNS,
  });
  const usageSessionId = props.sessionId ?? sessionId;
  const replyIds = turns.flatMap((turn, index) => turnWindow.isMounted(index)
    ? turn.groups.flatMap((group) => group.kind === "message"
        && group.message.sessionId === usageSessionId && showReplyUsage(group.message, runningTurnMessageIds)
      ? [group.message.id] : [])
    : []);
  const replyUsage = useReplyUsage(props.client, usageSessionId, replyIds);
  const windowState = useRef({ turns, turnWindow, processes });
  windowState.current = { turns, turnWindow, processes };
  const onLocated = props.onLocated;
  const finishLocate = useCallback(() => {
    setLocateFold(null);
    onLocated?.();
  }, [onLocated]);
  useImperativeHandle(
    props.windowHandle,
    () => ({
    mountRecord: (recordKey: string) => {
      const { turns, turnWindow } = windowState.current;
        const index = turns.findIndex((turn) =>
          searchRecordKeys(turn.groups).split(" ").includes(recordKey),
        );
      if (index < 0 || turnWindow.isMounted(index)) return false;
      turnWindow.mount(turns[index].key);
      return true;
    },
    locateRecord: (recordKey: string, at: string) => {
      const { turns, turnWindow, processes } = windowState.current;
      let index = -1;
      turns.forEach((turn, position) => {
        if (compareTimestamps(turn.groups[0].at, at) <= 0) index = position;
      });
      const key = index < 0 ? undefined : turnProcessKey(turns[index], index);
        if (
          key === undefined ||
          !processes?.summaries[key] ||
          processes.loads[key]?.complete
        )
          return false;
      if (!turnWindow.isMounted(index)) turnWindow.mount(turns[index].key);
        setLocateFold((current) =>
          current?.key === key && current.recordKey === recordKey
            ? current
            : { key, recordKey },
        );
      return true;
    },
    }),
    [],
  );
  // A running turn shows its latest activity, so its newest records load without
  // waiting for the fold to open. Each summary is tried once; reopening the
  // fold retries a failure.
  const autoLoaded = useRef(new WeakSet<object>());
  useEffect(() => {
    if (!processes || props.expandGroups) return;
    turns.forEach((turn, index) => {
      const key = turnProcessKey(turn, index);
      const stats = key === undefined ? undefined : processes.summaries[key];
      if (!stats || processes.loads[key!] || autoLoaded.current.has(stats))
        return;
      if (turnSettled(turn, turn === turns.at(-1), props.busy)) return;
      autoLoaded.current.add(stats);
      void processes.load(turn.userMessageId ?? null).then((result) => {
        if (result && "error" in result)
          props.onError(`加载工作过程失败: ${errorMessage(result.error)}`);
      });
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [turns, processes, props.busy, props.expandGroups]);
  const streamingHasImage = useMemo(() => markdownImages(props.streamingText).length > 0, [props.streamingText]);
  const turnContents = useMemo(() => {
    const imagePreviews = new Map<string, TurnImagePreview>();
    turns.forEach((turn, index) => {
      if (index === turns.length - 1 && streamingHasImage) return;
      const preview = selectTurnImagePreview(turn, props.workspacePath);
      if (preview) imagePreviews.set(preview.key, preview);
    });
    // Older replies cannot be regenerated while a turn is running.
    let latestAssistantId: string | undefined;
    for (let index = props.items.length - 1; index >= 0; index -= 1) {
      const candidate = props.items[index];
      if (
        candidate.kind === "message" &&
        candidate.message.role === "assistant"
      ) {
        latestAssistantId = candidate.message.id;
        break;
      }
    }
    // Files the daemon already recorded show their own card; replies skip them.
    const artifactPaths = new Set<string>();
    for (const candidate of props.items) {
      if (candidate.kind !== "artifact") continue;
      const path = resolveWorkspacePath(
        candidate.artifact.path,
        props.workspacePath,
      );
      if (path) artifactPaths.add(path);
    }
    const renderGroup = (
      item: TimelineGroup,
      artifactReply?: { userMessage: Message; latest: boolean },
      replyImage?: Extract<TimelineGroup, { kind: "artifact" }>["artifact"],
      settledOutput = false,
    ) => {
      // These artifacts are runnable only through an authorized reply fence.
      if (item.kind === "artifact" && item.artifact.kind === "interactive-chart") return null;
      const imagePreview = imagePreviews.get(timelineGroupKey(item));
      const finalReply =
        item.kind === "message" &&
        item.message.role === "assistant" &&
        (item.message.assistantKind === "final" ||
          item.message.assistantKind === undefined) &&
        !runningTurnMessageIds?.has(item.message.id);
      const usageControl = props.client && item.kind === "message" && usageSessionId
        && item.message.sessionId === usageSessionId && showReplyUsage(item.message, runningTurnMessageIds)
        ? <ReplyUsageControl usage={replyUsage.get(item.message.id)} />
        : null;
      return (
        <Fragment key={timelineGroupKey(item)}>
          {item.kind === "message" ? (
          item.message.role === "user" ? (
            item.message.steered ? (
              <div
                key={item.message.id}
                className="steer-note"
                data-history-anchor={`message:${item.message.id}`}
              >
                <div>
                  <span className="steer-note-label">引导：</span>
                  {item.message.content}
                </div>
                {!!item.message.attachments?.length && (
                  <div className="message-attachments">
                    {item.message.attachments.map((attachment) => (
                        <MessageAttachmentPreview
                          key={attachment.path}
                          attachment={attachment}
                          onOpenFile={
                            props.onOpenAttachment ?? props.onOpenFile
                          }
                        />
                    ))}
                  </div>
                )}
              </div>
              ) : (
                <div
              key={item.message.id}
              className="message-entry user"
              data-user-message-id={item.message.id}
              data-history-anchor={`message:${item.message.id}`}
            >
              <div className={`bubble user${editingMessageId === item.message.id ? " is-editing" : ""}`}>
                    {editingMessageId !== item.message.id && item.message.attachments &&
                      item.message.attachments.length > 0 && (
                        <div className="message-attachments">
                          {item.message.attachments.map((attachment) => (
                            <MessageAttachmentPreview
                              key={attachment.path}
                              attachment={attachment}
                              onOpenFile={
                                props.onOpenAttachment ?? props.onOpenFile
                              }
                            />
                          ))}
                        </div>
                      )}
                {editingMessageId === item.message.id ? (
                  <SentMessageEditor
                    key={item.message.id}
                    content={item.message.content}
                    attachments={editingAttachments}
                    client={props.client}
                    sessionId={sessionId}
                    workspaceId={props.workspaceId}
                    slashCommands={props.slashCommands}
                    goalMode={editingAsGoal}
                    allowGoal
                    onChange={setDraft}
                    onAddAttachments={(added) =>
                      setEditingAttachments((attachments) => {
                        const existing = new Set(attachments.map((attachment) => attachment.path));
                        return [...attachments, ...added.filter((attachment) => !existing.has(attachment.path))];
                      })
                    }
                    onAttachingChange={setEditingAttachmentsPending}
                    onRemoveAttachment={(path) =>
                      setEditingAttachments((attachments) =>
                        attachments.filter((attachment) => attachment.path !== path),
                      )
                    }
                    onOpenAttachment={props.onOpenAttachment ?? props.onOpenFile}
                    onToggleGoal={() => setEditingAsGoal((value) => !value)}
                    onError={props.onError}
                    onKeyDown={(event) => {
                      if (event.key === "Escape") bridge.cancelEditing();
                      if (
                        event.key === "Enter" &&
                        (event.ctrlKey || event.metaKey)
                      )
                        void bridge.saveMessage(item.message);
                    }}
                  />
                ) : item.message.content ? (
                  <SentMessageContent content={item.message.content} pastedText={item.message.pastedText} />
                ) : null}
                {props.renderMessageSupplement?.(item.message)}
              </div>
              <div className="message-footer">
                <MessageTime at={item.message.createdAt} />
                <div className="message-actions">
                  {!props.compact && item.message.id === goalMessageId && (
                    <span className="message-goal-marker">
                      <Target size={13} aria-hidden="true" />
                      设为目标
                    </span>
                  )}
                  {!props.compact && editingMessageId === item.message.id ? (
                    <>
                      <TooltipButton
                        type="button"
                        className="msg-action"
                        title="发送修改"
                        aria-label="发送修改"
                        disabled={!canSendComposer(
                          draft,
                          editingAttachments.map((attachment) => attachment.path),
                        ) || saving || editingAttachmentsPending}
                            onClick={() =>
                              void bridge.saveMessage(item.message)
                            }
                      >
                        {saving ? (
                          <LoaderCircle className="spin" size={15} />
                        ) : (
                          <Check size={15} />
                        )}
                      </TooltipButton>
                      <TooltipButton
                        type="button"
                        className="msg-action"
                        title="取消修改"
                        aria-label="取消修改"
                        onClick={bridge.cancelEditing}
                      >
                        <X size={15} />
                      </TooltipButton>
                    </>
                  ) : (
                    <>
                      <CopyButton
                        className="msg-copy"
                        label="复制消息"
                        content={item.message.content}
                        onError={bridge.reportError}
                      />
                      {!props.compact && hasRewrite && <TooltipButton
                        type="button"
                        className="msg-action"
                        title="修改消息"
                        aria-label="修改消息"
                        onClick={() => bridge.startEditing(item.message)}
                      >
                        <Pencil size={15} />
                      </TooltipButton>}
                    </>
                  )}
                </div>
              </div>
            </div>
              )
          ) : item.message.role === "tool" ? (
            <div
              key={item.message.id}
              className="bubble tool-transcript"
              data-history-anchor={`message:${item.message.id}`}
            >
              <span>工具记录</span>
              <Md
                imagePreview="none"
                workspacePath={props.workspacePath}
                onOpenFile={bridge.openFile}
                onOpenUrl={bridge.openUrl}
              >
                {item.message.content}
              </Md>
              {props.renderMessageSupplement?.(item.message)}
            </div>
          ) : item.message.assistantKind === "interim" ? (
              <InterimReply
                message={item.message}
                running={Boolean(runningTurnMessageIds?.has(item.message.id))}
                workspacePath={props.workspacePath}
                onOpenFile={bridge.openFile}
                onOpenUrl={bridge.openUrl}
              />
          ) : (
            <div
              key={item.message.id}
              className={`message-entry assistant${finalReply ? " is-final" : " is-commentary"}`}
              data-history-anchor={`message:${item.message.id}`}
            >
              <div className="bubble assistant">
                <DeepThinking text={item.message.reasoning} />
                <Md
                  imagePreview={imagePreview?.kind === "markdown" ? "last" : "none"}
                  workspacePath={props.workspacePath}
                  onOpenFile={bridge.openFile}
                  onOpenUrl={bridge.openUrl}
                  interactiveChart={settledOutput && finalReply && htmlScope?.sessionId === item.message.sessionId
                    ? htmlScope : undefined}
                >
                  {item.message.content}
                </Md>
                {props.renderMessageSupplement?.(item.message)}
              </div>
                {(allowLocalFiles ? replyFileArtifacts(
                  item.message,
                  props.workspacePath,
                  artifactPaths,
                ) : []).map((artifact) => (
                <ArtifactDelivery
                  key={artifact.id}
                  artifact={artifact}
                  imagePreview={imagePreview?.kind === "file" && imagePreview.path === artifact.path}
                  workspacePath={props.workspacePath}
                  workspacePaths={props.workspacePaths}
                  onOpenFile={bridge.openFile}
                  onError={bridge.reportError}
                />
              ))}
                {finalReply && (
                  <div className="message-footer">
                <MessageTime at={item.message.createdAt} />
                <div className="message-actions">
                  {replyImage && !item.message.content.trim() ? (
                    <ImageCopyButton
                      path={resolveWorkspacePath(replyImage.path, props.workspacePath)}
                      onError={bridge.reportError}
                    />
                  ) : (
                    <CopyButton
                      className="msg-copy"
                      label="复制消息"
                      content={item.message.content}
                      onError={bridge.reportError}
                    />
                  )}
                      {!props.compact &&
                        props.client &&
                        item.message.sessionId &&
                        !runningTurnMessageIds?.has(item.message.id) && (
                    <TooltipButton
                      type="button"
                      className="msg-action session-review-trigger"
                      aria-label="第二意见：让另一模型检查"
                      title="第二意见：让另一模型检查"
                            aria-expanded={
                              reviewTarget?.messageId === item.message.id
                            }
                            onClick={() =>
                              setReviewTarget((current) =>
                                current?.messageId === item.message.id
                                  ? null
                                  : {
                                      sessionId: item.message.sessionId,
                                      messageId: item.message.id,
                                    },
                              )
                            }
                    >
                      <ScanSearch size={15} />
                    </TooltipButton>
                  )}
                  {!props.compact && props.client && canSpeak && (
                    <SpeakButton
                      client={props.client}
                      text={item.message.content}
                      disabled={props.busy}
                      onError={bridge.reportError}
                    />
                  )}
                  {!props.compact && hasRewrite && <TooltipButton
                    type="button"
                    className="msg-action"
                    title="重新生成"
                    aria-label="重新生成"
                        disabled={
                          saving ||
                          (props.busy && item.message.id !== latestAssistantId)
                        }
                        onClick={() =>
                          void bridge.regenerateMessage(item.message)
                        }
                  >
                    <RefreshCw size={15} />
                  </TooltipButton>}
                  {!props.compact && hasFork && (
                    <TooltipButton
                      type="button"
                      className="msg-action"
                          title={
                            runningTurnMessageIds?.has(item.message.id)
                              ? "本轮完成后可分支"
                              : "创建聊天分支"
                          }
                      aria-label="创建聊天分支"
                          disabled={
                            Boolean(
                              runningTurnMessageIds?.has(item.message.id),
                            ) || forkingMessageId !== null
                          }
                      onClick={() => {
                            void bridge
                              .fork(item.message.id)
                              .finally(() => setForkingMessageId(null));
                      }}
                    >
                          {forkingMessageId === item.message.id ? (
                            <LoaderCircle className="spin" size={15} />
                          ) : (
                            <GitBranch size={15} />
                          )}
                    </TooltipButton>
                  )}
                </div>
                {usageControl}
                  </div>
                )}
                {!finalReply && usageControl && <div className="message-footer">{usageControl}</div>}
                {!props.compact &&
                  finalReply &&
                  props.client &&
                  reviewTarget &&
                  reviewTarget.messageId === item.message.id &&
                  reviewTarget.sessionId === item.message.sessionId &&
                  reviewTarget.sessionId === sessionId && (
                <SessionReviewPanel
                  client={props.client}
                  sessionId={reviewTarget.sessionId}
                  primaryMessageId={reviewTarget.messageId}
                  busy={props.busy}
                  onClose={() => setReviewTarget(null)}
                />
              )}
            </div>
          )
        ) : item.kind === "artifact" ? (
          <div
            key={item.artifact.id}
            data-history-anchor={`artifact:${item.artifact.id}`}
          >
            <ArtifactDelivery
              artifact={item.artifact}
              imagePreview={imagePreview?.kind === "artifact"}
              workspacePath={props.workspacePath}
              workspacePaths={props.workspacePaths}
              onOpenFile={bridge.openFile}
              onError={bridge.reportError}
            />
            {artifactReply && (
              <div className="message-footer artifact-reply-footer">
                <MessageTime at={item.artifact.createdAt} />
                <div className="message-actions">
                  {fileTypeInfo(item.artifact.path, item.artifact.kind).type === "image" && (
                    <ImageCopyButton
                      path={resolveWorkspacePath(item.artifact.path, props.workspacePath)}
                      onError={bridge.reportError}
                    />
                  )}
                  {!props.compact && hasRewrite && (
                    <TooltipButton
                      type="button"
                      className="msg-action"
                      title="重新生成"
                      aria-label="重新生成"
                      disabled={saving || (props.busy && !artifactReply.latest)}
                      onClick={() =>
                        void bridge.regenerateUserMessage(
                          artifactReply.userMessage,
                        )
                      }
                    >
                      <RefreshCw size={15} />
                    </TooltipButton>
                  )}
                </div>
              </div>
            )}
          </div>
        ) : (
            <ToolSegment
              calls={item.calls}
              expanded={props.compact ? false : props.expandGroups}
              client={props.client}
              onRollback={props.compact ? undefined : bridge.rollback}
            />
        )}
        </Fragment>
      );
    };
    const lastTurn = turns.at(-1);
    return turns.map((turn, turnIndex) => {
      const endKey = timelineGroupKey(turn.groups[turn.groups.length - 1]);
      const turnPlan = turnPlanEnds.get(endKey);
      const planNode =
        turnPlan && turnPlan.anchorMessageId !== runningAnchor ? (
          <TurnPlanSummary plan={turnPlan.tasks} />
        ) : null;
      const isLast = turn === lastTurn;
      const settled = turnSettled(turn, isLast, props.busy);
      const { process, output } = completedTurnContent(turn);
      const hasFinalAssistant = output.some(
        (candidate) =>
          candidate.kind === "message" &&
          candidate.message.role === "assistant" &&
          candidate.message.assistantKind !== "interim",
      );
      const userGroup = turn.groups[0];
      const renderOutputGroup = (group: TimelineGroup, index: number) => {
        const artifactReply =
          settled &&
          !hasFinalAssistant &&
          group.kind === "artifact" &&
          index === output.length - 1 &&
          userGroup?.kind === "message" &&
          userGroup.message.role === "user"
            ? { userMessage: userGroup.message, latest: isLast }
            : undefined;
        const replyImage =
          group.kind === "message" &&
          group.message.role === "assistant" &&
          !group.message.content.trim()
            ? output
                .slice(0, index)
                .reverse()
                .find(
                  (candidate): candidate is Extract<TimelineGroup, { kind: "artifact" }> =>
                    candidate.kind === "artifact" &&
                    fileTypeInfo(candidate.artifact.path, candidate.artifact.kind).type === "image",
                )?.artifact
            : undefined;
        return renderGroup(group, artifactReply, replyImage, settled);
      };
      // Folded work whose records stay on the daemon until the fold opens.
      const processKey = props.expandGroups
        ? undefined
        : turnProcessKey(turn, turnIndex);
      const stats =
        processKey === undefined ? undefined : processes?.summaries[processKey];
      const records =
        stats && processes
          ? foldRecords(stats, processes.loads[processKey!], () =>
              processes.load(turn.userMessageId ?? null),
            )
        : undefined;
      const changes =
        !props.compact &&
        turn.userMessageId &&
        !(isLast && props.busy) &&
        turnHasFileWrites(turn, stats) ? (
          <TurnChangesCard turnId={turn.userMessageId} />
        ) : null;
      const collapse =
        !props.compact &&
        settled &&
        !props.expandGroups &&
        (process.length > 0 ||
          stats !== undefined ||
          planNode !== null ||
          changes !== null);
      const live =
        settled || props.expandGroups || props.compact
          ? undefined
          : liveTurnContent(turn);
      const separatorAt = props.expandGroups
        ? undefined
        : separators.get(turn.key);
      return {
        header: (
          <Fragment key={`${turn.key}:header`}>
        {separatorAt && <ConversationTimeSeparator at={separatorAt} />}
        {turn.userMessageId && renderGroup(turn.groups[0])}
          </Fragment>
        ),
        body: (
          <Fragment key={`${turn.key}:body`}>
            {collapse ? (
              <>
                <CompletedProcess
                  timing={turn.timing}
                  stats={stats}
                  records={records}
                  locateKey={
                    locateFold && locateFold.key === processKey
                      ? locateFold.recordKey
                      : undefined
                  }
                  onLocated={finishLocate}
                  recordKeys={searchRecordKeys(process)}
                >
                  {() => (
                    <>
              {process.map((group) => renderGroup(group))}
              {planNode}
              {changes}
                    </>
                  )}
          </CompletedProcess>
          {output.map(renderOutputGroup)}
              </>
            ) : (
              <>
                {live &&
                  (live.earlier.length > 0 ||
                    (records && !records.complete)) && (
                    <CompletedProcess
                      summary={`上 ${earlierCount(live, stats)} 条消息`}
                      records={records}
                      locateKey={
                        locateFold && locateFold.key === processKey
                          ? locateFold.recordKey
                          : undefined
                      }
                      onLocated={finishLocate}
                      recordKeys={searchRecordKeys(live.earlier)}
                    >
            {() => live.earlier.map((group) => renderGroup(group))}
                    </CompletedProcess>
                  )}
                {props.expandGroups
                  ? turn.groups
                      .slice(turn.userMessageId ? 1 : 0)
                      .map((group) => {
                        const outputIndex = output.indexOf(group);
                        return outputIndex >= 0
                          ? renderOutputGroup(group, outputIndex)
                          : renderGroup(group);
                      })
                  : settled
                    ? output.map(renderOutputGroup)
                    : (
                        live?.recent ??
                        turn.groups.slice(turn.userMessageId ? 1 : 0)
                      ).map((group) => renderGroup(group))}
          {planNode}
          {changes}
              </>
            )}
          </Fragment>
        ),
      };
    });
  }, [
    props.items,
    props.busy,
    streamingHasImage,
    props.workspacePath,
    props.workspacePaths,
    props.expandGroups,
    props.compact,
    props.client,
    replyUsage,
    usageSessionId,
    htmlScope,
    editingMessageId,
    editingAttachments,
    editingAttachmentsPending,
    editingAsGoal,
    draft,
    saving,
    forkingMessageId,
    runningTurnMessageIds,
    goalMessageId,
    turnPlanEnds,
    runningAnchor,
    hasFork,
    hasRewrite,
    allowLocalFiles,
    props.renderMessageSupplement,
    canSpeak,
    bridge,
    turns,
    separators,
    reviewTarget,
    sessionId,
    processes,
    locateFold,
    finishLocate,
  ]);

  // The live reply streams at the end of the current turn, where its message
  // lands when it is created, rather than below approval and question cards.
  const streaming =
    props.streamingText || props.streamingReasoning ? (
    <div className="message-entry assistant is-streaming">
      <div className="bubble assistant">
          <DeepThinking
            text={props.streamingReasoning}
            streaming={props.busy && !props.streamingText}
          />
        <Md
          streaming
          imagePreview="last"
          workspacePath={props.workspacePath}
          onOpenFile={props.onOpenFile}
          onOpenUrl={props.onOpenUrl}
        >
          {props.streamingText}
        </Md>
      </div>
    </div>
  ) : null;
  const activity = props.showActivity ? (
    <TurnActivityTail progress={props.progress} />
  ) : null;
  return (
    <div className="timeline-inner" ref={listRef}>
      {turns.map((turn, index) => (
        <TimelineTurnFrame
          key={turn.key}
          turn={turn}
          mounted={turnWindow.isMounted(index)}
          placeholderHeight={turnWindow.placeholderHeight}
        >
          {turnContents[index].header}
          {index === turns.length - 1 && props.status}
          {turnContents[index].body}
          {index === turns.length - 1 && streaming}
          {index === turns.length - 1 && activity}
        </TimelineTurnFrame>
      ))}
      {turns.length === 0 && (
        <>
          {props.status}
          {streaming}
          {activity}
        </>
      )}
      <ConfirmDialog
        open={pendingRewrite !== null}
        tone="danger"
        title={
          pendingRewrite?.kind === "regenerate"
            ? "停止当前任务并重新生成？"
            : "停止当前任务并发送修改？"
        }
        description="当前正在运行的任务会被停止，之后从这条消息重新开始。"
        confirmLabel="停止并继续"
        onCancel={() => setPendingRewrite(null)}
        onConfirm={() => {
          const request = pendingRewrite;
          setPendingRewrite(null);
          if (request) void rewrite(request, true);
        }}
      />
      {props.questions.map((question) => (
        <QuestionCard
          key={question.id}
          question={question}
          onResolve={props.onResolveQuestion}
          workspacePath={props.workspacePath}
          onOpenFile={props.onOpenFile}
          onOpenUrl={props.onOpenUrl}
        />
      ))}
    </div>
  );
}
