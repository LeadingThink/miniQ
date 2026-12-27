import { AutomaticVoice } from "../automaticVoice";
import { isMicrophonePermissionError } from "../microphonePermission";
import { startVoiceCapture, type VoiceCapture } from "../voiceCapture";
import type { VoiceTranscriber } from "../voiceTranscription";

export interface VoiceSource {
  transcriber?: VoiceTranscriber;
  preferLocal?: boolean;
}

interface Recognition {
  lang: string;
  onresult: (event: { results: SpeechRecognitionResultList }) => void;
  onerror: (event: { error: string }) => void;
  onend: () => void;
  start(): void;
  abort(): void;
}

type Recognizer = new () => Recognition;
function browserRecognizer() {
  const platform = window as Window & { SpeechRecognition?: Recognizer; webkitSpeechRecognition?: Recognizer };
  return platform.SpeechRecognition ?? platform.webkitSpeechRecognition;
}

function canCapture(source: VoiceSource) {
  return (source.transcriber || source.preferLocal) && typeof navigator.mediaDevices?.getUserMedia === "function"
    && typeof AudioContext === "function";
}

export function voiceUnavailable(source: VoiceSource) {
  if (typeof window === "undefined" || typeof window.speechSynthesis?.speak !== "function"
    || typeof window.speechSynthesis.cancel !== "function" || typeof window.SpeechSynthesisUtterance !== "function") {
    return "当前设备不支持语音朗读";
  }
  return canCapture(source) || browserRecognizer() ? "" : "当前设备无法使用语音识别";
}

const denied = "请允许麦克风和语音识别权限后重试";
const silent = "没有听清，请重新开启语音对话";

export function listenOnce(source: VoiceSource, signal: AbortSignal, transcribing: () => void): Promise<string> {
  return new Promise((resolve, reject) => {
    const fail = (message: string) => reject(new Error(message));
    const timeout = setTimeout(() => fail("聆听超时，请重新开启语音对话"), 180_000);
    signal.addEventListener("abort", () => clearTimeout(timeout), { once: true });
    if (!canCapture(source)) {
      const Recognizer = browserRecognizer();
      if (!Recognizer) return fail("当前设备无法使用语音识别");
      const recognition = new Recognizer();
      recognition.lang = "zh-CN";
      recognition.onresult = ({ results }) => resolve(Array.from(results, result => result[0].transcript).join("").trim());
      recognition.onerror = ({ error }) => fail(error === "not-allowed" || error === "service-not-allowed" ? denied
        : error === "no-speech" ? silent : "系统语音识别不可用，请检查麦克风或网络");
      recognition.onend = () => fail(silent);
      signal.addEventListener("abort", () => recognition.abort(), { once: true });
      recognition.start();
      return;
    }

    let capture: VoiceCapture | undefined;
    let voice: AutomaticVoice | undefined;
    let voiced = 0;
    let quiet = 0;
    let finishing = false;
    signal.addEventListener("abort", () => voice?.cancel(), { once: true });
    const unavailable: VoiceTranscriber = async () => { throw new Error("本机语音识别不可用，请配置语音转写模型"); };
    void startVoiceCapture(signal, (samples, rate) => {
      if (signal.aborted || finishing || !samples.length) return;
      voice ??= new AutomaticVoice(source.transcriber ?? unavailable, rate, () => {}, undefined, source.preferLocal);
      voice.append(samples);
      // Match the silence threshold in VoiceTranscription; require speech before ending a turn.
      const power = samples.reduce((sum, sample) => sum + sample * sample, 0) / samples.length;
      if (power >= 0.000064) {
        voiced += samples.length / rate;
        quiet = 0;
      } else quiet += samples.length / rate;
      if (voiced < 0.2 && voice.duration >= 15) return fail(silent);
      if (voiced < 0.2 || quiet < 1) return;
      finishing = true;
      clearTimeout(timeout);
      capture?.stop();
      transcribing();
      void voice.finish().then(resolve, reject);
    }, () => fail("麦克风录音已中断")).then((handle) => {
      capture = handle;
      if (signal.aborted || finishing) handle.stop();
    }, error => fail(isMicrophonePermissionError(error) ? denied : "无法启动麦克风，请检查录音权限"));
  });
}
