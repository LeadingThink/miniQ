// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { MobileChatMessage } from "../mobileChatData";
import { startVoiceCapture } from "../voiceCapture";
import { MobileVoiceChat } from "./MobileVoiceChat";

vi.mock("../voiceCapture", () => ({ startVoiceCapture: vi.fn() }));
class Recognition {
  onresult!: (event: { results: { transcript: string }[][] }) => void;
  onerror!: (event: { error: string }) => void;
  start() { inputs.push(this); }
  abort = vi.fn();
}
class Speech {
  constructor(public text: string) {}
  onend!: () => void;
  onerror!: () => void;
}
const inputs: Recognition[] = [];
const synth = { speak: vi.fn<(speech: Speech) => void>(), cancel: vi.fn() };
beforeEach(() => {
  vi.stubGlobal("speechSynthesis", synth);
  vi.stubGlobal("SpeechSynthesisUtterance", Speech);
  vi.stubGlobal("webkitSpeechRecognition", Recognition);
});
afterEach(() => {
  cleanup();
  inputs.length = 0;
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});
function setup(transcriber?: () => Promise<string>) {
  const props = { transcriber, busy: false, disabled: false, messages: [] as MobileChatMessage[],
    send: vi.fn(() => true), stop: vi.fn(), onActiveChange: vi.fn() };
  const view = render(<MobileVoiceChat {...props} />);
  function update(busy: boolean, content = "回答", status?: MobileChatMessage["status"]) {
    const id = String(inputs.length);
    view.rerender(<MobileVoiceChat {...props} busy={busy} messages={[
      { id, role: "user", content: "问题" },
      { id: `a${id}`, role: "assistant", content, replyTo: id, status, reasoning: "不朗读" },
    ]} />);
  }
  return { ...props, view, update };
}
function click(name: string) { fireEvent.click(screen.getByRole("button", { name })); }
async function question(input = inputs.at(-1)!) {
  await act(async () => input.onresult({ results: [[{ transcript: " 问题 " }]] }));
}

it("waits for opt-in, reads only final answers, then listens again until stopped", async () => {
  const chat = setup();
  expect(inputs).toHaveLength(0);
  click("开启语音对话");
  for (let i = 0; i < 2; i++) {
    await question();
    expect(chat.send).toHaveBeenLastCalledWith("问题");
    chat.update(true, "部分");
    expect(synth.speak).toHaveBeenCalledTimes(i);
    chat.update(false);
    const speech = synth.speak.mock.calls[i][0];
    expect(speech.text).toBe("回答");
    act(() => speech.onend());
    expect(inputs).toHaveLength(i + 2);
  }
  click("停止语音对话");
  expect(inputs[2].abort).toHaveBeenCalledOnce();
  await question();
  expect(chat.send).toHaveBeenCalledTimes(2);
  expect(chat.onActiveChange.mock.calls).toEqual([[true], [false]]);
});

it("interrupts generation before reopening the mic and discards late playback callbacks", async () => {
  const chat = setup();
  click("开启语音对话");
  await question();
  chat.update(true);
  click("打断");
  expect(chat.stop).toHaveBeenCalledOnce();
  expect(inputs).toHaveLength(1);
  chat.update(false, "部分", "interrupted");
  expect(synth.speak).not.toHaveBeenCalled();
  await question();
  chat.update(false);
  const late = synth.speak.mock.calls[0][0].onend;
  click("打断");
  expect(synth.cancel).toHaveBeenCalledOnce();
  act(() => late());
  expect(inputs).toHaveLength(3);
  chat.view.unmount();
  expect(inputs[2].abort).toHaveBeenCalledOnce();
});

it("aborts a pending reply on pagehide", async () => {
  const chat = setup();
  click("开启语音对话");
  await question();
  chat.update(true);
  fireEvent(window, new Event("pagehide"));
  chat.update(false);
  expect(chat.stop).toHaveBeenCalledOnce();
  expect(synth.speak).not.toHaveBeenCalled();
});

it("explains missing capabilities and denied permissions without retrying", async () => {
  vi.stubGlobal("webkitSpeechRecognition", undefined);
  const chat = setup();
  expect(screen.getByText(/无法使用语音识别/)).toBeTruthy();
  vi.stubGlobal("webkitSpeechRecognition", Recognition);
  chat.update(false);
  click("开启语音对话");
  await act(async () => inputs[0].onerror({ error: "not-allowed" }));
  expect(screen.getByText(/权限/)).toBeTruthy();
  expect(inputs).toHaveLength(1);
  expect(chat.send).not.toHaveBeenCalled();
});

it("uses VoiceInput capture and transcription when supplied and ignores a late result", async () => {
  vi.stubGlobal("navigator", { mediaDevices: { getUserMedia: vi.fn() } });
  vi.stubGlobal("AudioContext", class {});
  let finish!: (value: string) => void;
  const transcriber = vi.fn(() => new Promise<string>(resolve => { finish = resolve; }));
  const stop = vi.fn();
  vi.mocked(startVoiceCapture).mockResolvedValue({ stop });
  const chat = setup(transcriber);
  await act(async () => click("开启语音对话"));
  const [, samples] = vi.mocked(startVoiceCapture).mock.calls[0];
  await act(async () => {
    samples(new Float32Array(16000).fill(0.1), 16000);
    samples(new Float32Array(16000), 16000);
  });
  expect(inputs).toHaveLength(0);
  expect(stop).toHaveBeenCalledOnce();
  expect(transcriber).toHaveBeenCalledOnce();
  click("停止语音对话");
  await act(async () => finish("迟到的结果"));
  expect(chat.send).not.toHaveBeenCalled();
});
