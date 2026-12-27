import { AudioLines, Mic, Square } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { mobileMessageText, type MobileChatMessage } from "../mobileChatData";
import { listenOnce, voiceUnavailable, type VoiceSource } from "./mobileVoiceChatInput";
import "./MobileVoiceChat.css";

interface Props extends VoiceSource {
  messages: MobileChatMessage[];
  busy: boolean;
  disabled: boolean;
  send: (text: string) => boolean;
  stop: () => void;
  onActiveChange: (active: boolean) => void;
}

const labels = {
  listening: "请说话，停顿后自动发送",
  recognizing: "正在识别",
  waiting: "正在回答",
  interrupting: "正在打断",
  speaking: "正在朗读",
};
type Phase = keyof typeof labels;
interface Session {
  phase: Phase;
  input?: AbortController;
  speech?: SpeechSynthesisUtterance;
  question?: string;
  previousId?: string;
  sawBusy?: boolean;
}

function cancelSpeech(session: Session) {
  if (!session.speech) return;
  session.speech.onend = session.speech.onerror = null;
  session.speech = undefined;
  window.speechSynthesis.cancel();
}

export function MobileVoiceChat(props: Props) {
  const latest = useRef(props);
  latest.current = props;
  const current = useRef<Session | null>(null);
  const [phase, setPhase] = useState<Phase | null>(null);
  const [error, setError] = useState("");
  const unavailable = voiceUnavailable(props);

  function end(message = "") {
    const session = current.current;
    if (!session) return;
    current.current = null;
    session.input?.abort();
    cancelSpeech(session);
    if (session.phase === "waiting") latest.current.stop();
    setPhase(null);
    setError(message);
    latest.current.onActiveChange(false);
  }

  function transition(session: Session, next: Phase) {
    session.phase = next;
    setPhase(next);
  }

  async function listen(session: Session) {
    transition(session, "listening");
    const input = new AbortController();
    session.input = input;
    try {
      const text = await listenOnce(latest.current, input.signal, () => transition(session, "recognizing"));
      if (input.signal.aborted) return;
      input.abort();
      session.input = undefined;
      const chat = latest.current;
      if (!text) return end("没有听清，请重新开启语音对话");
      session.previousId = chat.messages.at(-1)?.id;
      session.sawBusy = false;
      session.question = text;
      if (chat.busy || chat.disabled || !chat.send(text)) return end("未能发送，请稍后重试");
      transition(session, "waiting");
    } catch (cause) {
      if (current.current === session) end(cause instanceof Error ? cause.message : "语音识别失败");
    }
  }

  function speak(session: Session, text: string) {
    transition(session, "speaking");
    try {
      const speech = new SpeechSynthesisUtterance(text);
      session.speech = speech;
      speech.lang = "zh-CN";
      speech.onend = () => {
        if (session.speech !== speech) return;
        session.speech = undefined;
        void listen(session);
      };
      speech.onerror = () => {
        if (session.speech === speech) end("朗读失败，请检查系统语音设置");
      };
      window.speechSynthesis.speak(speech);
    } catch { end("无法启动语音朗读"); }
  }

  function interrupt() {
    const session = current.current;
    if (session?.phase === "waiting") {
      transition(session, "interrupting");
      props.stop();
    } else if (session?.phase === "speaking") {
      cancelSpeech(session);
      void listen(session);
    }
  }

  useEffect(() => {
    const hide = () => end();
    const visibility = () => { if (document.hidden) end(); };
    window.addEventListener("pagehide", hide);
    document.addEventListener("visibilitychange", visibility);
    return () => {
      window.removeEventListener("pagehide", hide);
      document.removeEventListener("visibilitychange", visibility);
      end();
    };
  }, []);

  useEffect(() => {
    const session = current.current;
    if (!session) return;
    if (props.disabled || unavailable) return end(unavailable);
    if (props.busy) {
      session.sawBusy = true;
      if (session.phase !== "waiting" && session.phase !== "interrupting") end();
      return;
    }
    if (session.phase === "interrupting") return void listen(session);
    if (session.phase !== "waiting") return;
    const reply = props.messages.at(-1);
    if (!session.sawBusy && reply?.id === session.previousId) return;
    const question = props.messages.at(-2);
    if (!reply || reply.id === session.previousId || reply.role !== "assistant" || reply.status
      || question?.role !== "user" || mobileMessageText(question.content) !== session.question
      || (reply.replyTo && reply.replyTo !== question.id)) return end("本轮回答未完成，语音对话已停止");
    const text = mobileMessageText(reply.content).trim();
    if (!text) return end("本轮没有可朗读的内容");
    speak(session, text);
  }, [phase, props.busy, props.disabled, props.messages, unavailable]);

  return <div className="mobile-voice-chat">
    {!phase ? <>
      <button type="button" disabled={props.disabled || props.busy || Boolean(unavailable)} onClick={() => {
        if (current.current) return;
        const session: Session = { phase: "listening" };
        current.current = session;
        setError("");
        props.onActiveChange(true);
        void listen(session);
      }}><AudioLines size={17} />开启语音对话</button>
      <span role="status">{unavailable || error || "自动发送，连续追问"}</span>
    </> : <>
      <span role="status">{labels[phase]}</span>
      {(phase === "waiting" || phase === "speaking") && <button type="button" onClick={interrupt}><Mic size={16} />打断</button>}
      <button type="button" aria-label="停止语音对话" onClick={() => end()}><Square size={13} />停止</button>
    </>}
  </div>;
}
