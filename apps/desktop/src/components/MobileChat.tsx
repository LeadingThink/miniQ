import { ArrowDown, ArrowLeft, ArrowUp, FileText, Film, ImagePlus, ListTodo, RefreshCw, Settings, Sparkles, Square, X } from "lucide-react";
import { useContext, useEffect, useId, useMemo, useRef, useState } from "react";
import { handleComposerKeyDown } from "../composerInput";
import { readDraft, storeDraft } from "../composerDraft";
import { useTouchComposerInput } from "../hooks/useTouchComposerInput";
import { errorMessage } from "../errorMessage";
import { mobileAttachmentContent, readMobileAttachment, type PendingMobileAttachment } from "../mobileChatAttachments";
import { useConversationScroll } from "../hooks/useConversationScroll";
import { useMobileChat } from "../hooks/useMobileChat";
import { useMobileChatModels } from "../hooks/useMobileChatModels";
import { appleSpeechAvailable } from "../appleSpeech";
import { createMobileVoiceTranscriber } from "../mobileVoice";
import { VoiceInput } from "./VoiceInput";
import { VoiceTranscript } from "./VoiceTranscript";
import { insertTranscript } from "../voiceAudio";
import type { VoicePreview } from "../voiceTranscription";
import { MobileChatRow } from "./MobileChatRow";
import { MobileModelPicker } from "./MobileModelPicker";
import { MobileAttachmentPicker } from "./MobileAttachmentPicker";
import { BillingDialog } from "./BillingDialog";
import { MobilePlatformContext, MobilePlatformTitle } from "./MobilePlatformTitle";
import { draftKey, messageKey, useMobileThreads } from "../mobileThreads";
import { MobileChatLibrary } from "./MobileChatLibrary";
import { MobileVoiceChat } from "./MobileVoiceChat";
import "./MobileChat.css";

const starters = [
  { label: "排一下今天的事", prompt: "请按轻重缓急安排这些事：", Icon: ListTodo },
  { label: "帮我做个计划", prompt: "请帮我做一个分步计划，目标是：", Icon: Sparkles },
  { label: "帮我改写一段话", prompt: "请保留原意，把这段话改得自然、简洁：", Icon: FileText },
];
const followUps = ["说得再简单些", "举个例子", "列出下一步"];
const documentPrompts = ["总结这份文件", "提取待办事项"];
const attachmentPrompts = {
  image: ["解释这张图", "提取图中文字", "翻译图片"],
  video: ["总结这段视频", "列出关键时间点"],
  pdf: documentPrompts,
  text: documentPrompts,
};

type ChatProps = { apiKey: string; visible?: boolean; onBack: () => void; onSettings?: () => void; onAccount?: () => void };

export function MobileChat(props: ChatProps) {
  const library = useMobileThreads();
  return <ThreadChat key={library.current.id} {...props} library={library} />;
}

function ThreadChat(props: ChatProps & { library: ReturnType<typeof useMobileThreads> }) {
  const { library } = props;
  const platform = useContext(MobilePlatformContext);
  const visible = props.visible !== false && platform?.platform !== "zaiwen";
  const draftId = draftKey(library.current.id);
  const [talking, setTalking] = useState(false);
  const catalog = useMobileChatModels(props.apiKey);
  const [localSpeech, setLocalSpeech] = useState(false);
  useEffect(() => {
    let disposed = false;
    void appleSpeechAvailable().then((available) => { if (!disposed) setLocalSpeech(available); }).catch(() => {});
    return () => { disposed = true; };
  }, []);
  const transcriber = useMemo(() => catalog.transcribeModel
    ? createMobileVoiceTranscriber(props.apiKey, catalog.transcribeModel)
    : undefined, [props.apiKey, catalog.transcribeModel]);
  const canTranscribe = localSpeech || Boolean(catalog.transcribeModel);
  const [voicePreview, setVoicePreview] = useState<VoicePreview | null>(null);
  const textarea = useRef<HTMLTextAreaElement>(null);
  const voiceDraft = useRef({ text: "", start: 0, end: 0 });
  const chat = useMobileChat(props.apiKey, catalog.models.includes(catalog.model) ? catalog.model : "",
    messageKey(library.current.id), library.memory);
  const [draft, setDraftValue] = useState(() => readDraft(draftId));
  const setDraft = (value: string) => { setDraftValue(value); storeDraft(draftId, value); };
  const inputMode = useTouchComposerInput();
  const keyboardHintId = useId();
  const [pendingAttachment, setPendingAttachment] = useState<PendingMobileAttachment | null>(null);
  const [attachmentError, setAttachmentError] = useState<string | null>(null);
  const [readingAttachment, setReadingAttachment] = useState(false);
  const attachmentRead = useRef(0);
  // Keep the first rendered message stable when new messages arrive at the tail.
  const [windowStart, setWindowStart] = useState(() => {
    const index = Math.max(0, chat.messages.length - 30);
    return { id: chat.messages[index]?.id, index };
  });
  const firstIndex = chat.messages.findIndex((message) => message.id === windowStart.id);
  const startIndex = firstIndex < 0 ? Math.min(windowStart.index, chat.messages.length) : firstIndex;
  const contentVersion = useMemo(() => [chat.messages, chat.error, catalog.error, attachmentError],
    [chat.messages, chat.error, catalog.error, attachmentError]);
  const { scrollRef: feedRef, historyTopRef, onScroll,
    jumpToBottom: jumpToLatest, showJump: showLatest } = useConversationScroll({
    viewKey: draftId,
    cursorKey: startIndex > 0 ? chat.messages[startIndex]?.id ?? null : null,
    autoLoadOlder: true,
    hasOlder: startIndex > 0,
    loadOlder: () => {
      const index = Math.max(0, startIndex - 30);
      setWindowStart({ id: chat.messages[index]?.id, index });
    },
    contentVersion,
  });
  const ready = Boolean(props.apiKey) && !catalog.loading && catalog.models.includes(catalog.model);

  useEffect(() => () => { attachmentRead.current += 1; }, []);

  const blocked = chat.busy || voicePreview || talking || readingAttachment ? "请先结束当前输入或回答，再切换对话。"
    : pendingAttachment ? "请先发送或移除附件。"
    : chat.storageWarning || readDraft(draftId) !== draft ? "内容尚未保存，暂时无法切换对话。" : "";
  const send = () => {
    if (talking) return;
    const content = draft.trim();
    if ((!content && !pendingAttachment) || !ready || readingAttachment || voicePreview) return;
    const userContent = mobileAttachmentContent(content, pendingAttachment);
    if (chat.send(userContent)) {
      setDraft("");
      setPendingAttachment(null);
      jumpToLatest();
    }
  };
  const last = chat.messages.at(-1);
  const canSuggest = !talking && !draft && !voicePreview && !chat.busy && !readingAttachment;
  const suggestions = pendingAttachment
    ? attachmentPrompts[pendingAttachment.kind]
    : last?.role === "assistant" && !last.status && !chat.error ? followUps : [];
  const fillPrompt = (prompt: string) => {
    if (!canSuggest) return;
    setDraft(prompt);
    textarea.current?.focus();
  };

  const attachFile = async (file: File) => {
    const attempt = ++attachmentRead.current;
    setReadingAttachment(true);
    setAttachmentError(null);
    try {
      const attachment = await readMobileAttachment(file);
      if (attempt === attachmentRead.current) setPendingAttachment(attachment);
    } catch (cause) {
      if (attempt === attachmentRead.current) setAttachmentError(errorMessage(cause));
    } finally {
      if (attempt === attachmentRead.current) setReadingAttachment(false);
    }
  };

  return (
    <main className="mobile-chat">
      <header className="mobile-chat-header">
        <button type="button" className="icon-button" aria-label="返回" title="返回" onClick={props.onBack}><ArrowLeft size={18} /></button>
        <MobileChatLibrary library={library} blocked={blocked} disabled={talking || !!voicePreview} apiKey={props.apiKey} model={catalog.model} draft={draft} />
        <strong><MobilePlatformTitle fallback="移动问答" /></strong>
        {props.onSettings && <button type="button" className="icon-button" aria-label="设置" title="设置" onClick={props.onSettings}><Settings size={18} /></button>}
      </header>
      <section className="mobile-chat-feed" ref={feedRef} tabIndex={0} aria-label="问答记录" onScroll={onScroll}>
        <div ref={historyTopRef} aria-hidden="true" />
        {chat.messages.length === 0 && <div className="mobile-chat-empty">
          <span className="mobile-chat-empty-mark" aria-hidden="true"><Sparkles size={25} /></span>
          <h1>今天想聊点什么？</h1>
          <p>直接提问，或添加照片和文件一起问。</p>
          {canSuggest && !pendingAttachment && <div className="mobile-chat-quick-prompts" role="group" aria-label="常用任务">
            {starters.map(({ label, prompt, Icon }) => <button key={label} type="button" className="mobile-chat-quick-prompt"
              onClick={() => fillPrompt(prompt)}>
              <span><Icon size={17} aria-hidden="true" /></span><strong>{label}</strong><ArrowUp size={14} aria-hidden="true" />
            </button>)}
          </div>}
        </div>}
        {chat.messages.slice(startIndex).map((message) => (
          <MobileChatRow key={message.id} message={message} active={chat.busy && message.id === chat.activeMessageId} onDelete={chat.deleteMessage} />
        ))}
        {!props.apiKey && <div role="status">发送前请在设置中保存 Key 并同意隐私政策。{props.onSettings && <button type="button" onClick={props.onSettings}>前往设置</button>}</div>}
        {catalog.error && <div className="mobile-entry-error" role="alert">{catalog.error}<button type="button" className="mobile-chat-retry" onClick={catalog.reload}>重新加载模型</button></div>}
        {(chat.error || attachmentError) && <div className="mobile-entry-error" role="alert">{attachmentError || chat.error}</div>}
        <BillingDialog error={attachmentError || chat.error} onChangeKey={props.onSettings} onPurchase={props.onAccount} />
        {chat.storageWarning && <div className="mobile-entry-error" role="status">设备存储空间不足，本次内容暂时仅保留在当前页面；离开前请复制重要内容。</div>}
        {!chat.busy && chat.canRetry && <button type="button" className="mobile-chat-retry" disabled={!ready} onClick={() => { if (chat.retry()) jumpToLatest(); }}><RefreshCw size={14} />重新回答</button>}
        {showLatest && <button type="button" className="mobile-chat-jump" onClick={jumpToLatest}><ArrowDown size={14} />查看最新内容</button>}
      </section>
      <form className="mobile-chat-composer" aria-label="问答输入" onSubmit={(event) => { event.preventDefault(); send(); }}>
        {pendingAttachment && <div className="mobile-chat-media-chip">{pendingAttachment.kind === "video" ? <Film size={14} /> : pendingAttachment.kind === "image" ? <ImagePlus size={14} /> : <FileText size={14} />}<span title={pendingAttachment.name}>{pendingAttachment.name}</span><button type="button" aria-label={pendingAttachment.kind === "video" ? "移除视频" : pendingAttachment.kind === "image" ? "移除图片" : "移除文件"} title="移除附件" onClick={() => setPendingAttachment(null)}><X size={13} /></button></div>}
        {pendingAttachment?.kind === "video" && <p className="mobile-chat-media-hint">请使用支持视频理解的模型。</p>}
        {pendingAttachment?.kind === "pdf" && <p className="mobile-chat-media-hint">请使用支持 PDF 文件输入的模型。</p>}
        {canSuggest && suggestions.length > 0 && <div className="mobile-chat-suggestions" role="group" aria-label={pendingAttachment ? "询问附件" : "继续追问"}>
          {suggestions.map((text) => <button key={text} type="button" onClick={() => fillPrompt(text)}>{text}</button>)}
        </div>}
        {voicePreview && <VoiceTranscript preview={voicePreview} />}
        {visible && !draft && !pendingAttachment && !voicePreview && !readingAttachment && <MobileVoiceChat
          key={props.apiKey} transcriber={transcriber} preferLocal={localSpeech} messages={chat.messages} busy={chat.busy}
          send={text => { if (!chat.send(text)) return false; jumpToLatest(); return true; }} stop={chat.stop}
          disabled={!ready} onActiveChange={setTalking} />}
        <textarea disabled={talking} ref={textarea} value={draft} rows={2} aria-label="输入问题或任务" aria-describedby={keyboardHintId} enterKeyHint={inputMode.enterSends ? "send" : "enter"} placeholder="有什么想问的…" onChange={(event) => setDraft(event.target.value)} onKeyDown={(event) => handleComposerKeyDown(event, setDraft, send, inputMode)} />
        <div className="mobile-chat-composer-toolbar">
          <MobileModelPicker catalog={catalog} disabled={talking || chat.busy} />
          <MobileAttachmentPicker disabled={talking || readingAttachment} onAttachment={attachFile} onError={setAttachmentError} />
          {visible && canTranscribe && <VoiceInput key={props.apiKey} transcriber={transcriber} preferLocal={localSpeech} disabled={talking || readingAttachment}
            onStart={() => { voiceDraft.current = { text: draft, start: textarea.current?.selectionStart ?? draft.length, end: textarea.current?.selectionEnd ?? draft.length }; }}
            onPreview={setVoicePreview} onError={setAttachmentError} onTranscribed={(text) => {
              const input = textarea.current;
              setDraftValue((current) => {
                const saved = voiceDraft.current;
                const range = saved.text === current ? saved : { start: input?.selectionStart ?? current.length, end: input?.selectionEnd ?? current.length };
                const result = insertTranscript(current, text, range);
                storeDraft(draftId, result.value);
                requestAnimationFrame(() => { input?.focus(); input?.setSelectionRange(result.cursor, result.cursor); });
                return result.value;
              });
            }} />}
          {chat.busy ? <button type="button" className="mobile-chat-send" aria-label="停止" title="停止" onClick={chat.stop}><Square size={16} /></button>
            : <button type="submit" className="mobile-chat-send" aria-label="发送" title="发送" disabled={Boolean(voicePreview) || !ready || readingAttachment || (!draft.trim() && !pendingAttachment)}><ArrowUp size={20} /></button>}
        </div>
        <div id={keyboardHintId} className="mobile-chat-keyboard-hint">{inputMode.keyboardHint}</div>
      </form>
    </main>
  );
}
