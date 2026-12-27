// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { MobileChat } from "./MobileChat";
import { MOBILE_CHAT_STORAGE_KEY, MOBILE_MODEL_STORAGE_KEY } from "../mobileChatData";

vi.mock("./Md", () => ({ Md: ({ children }: { children: string }) => <div>{children}</div> }));

const catalog = [
  { id: "custom-chat", model_type: "chat" },
  { id: "gemini-test", model_type: "chat" },
  { id: "image-model", model_type: "image" },
];
const json = (value: unknown) => new Response(JSON.stringify(value), { status: 200 });
const doneResponse = (text: string) => new Response(`data: ${JSON.stringify({ choices: [{ delta: { content: text }, finish_reason: "stop" }] })}\n\n`);
const modelRequest = (url: unknown) => String(url).endsWith("/models");

function controlledResponse() {
  let controller!: ReadableStreamDefaultController<Uint8Array>;
  const cancel = vi.fn();
  const response = new Response(new ReadableStream<Uint8Array>({ start(value) { controller = value; }, cancel }));
  return { response, cancel,
    push: (value: unknown) => controller.enqueue(new TextEncoder().encode(`data: ${JSON.stringify(value)}\n\n`)),
    close: () => controller.close(),
  };
}

async function enterQuestion(text = "原问题") {
  await waitFor(() => expect(screen.getByRole("button", { name: "问答模型" }).hasAttribute("disabled")).toBe(false));
  fireEvent.change(screen.getByRole("textbox", { name: "输入问题或任务" }), { target: { value: text } });
  fireEvent.click(screen.getByRole("button", { name: "发送" }));
}

beforeEach(() => {
  localStorage.clear(); sessionStorage.clear();
  HTMLDialogElement.prototype.showModal = function () { this.open = true; };
  HTMLDialogElement.prototype.close = function () { this.open = false; };
});
afterEach(() => { cleanup(); vi.restoreAllMocks(); vi.unstubAllGlobals(); });

it("selects an available text model, supports search, and sends the selected model", async () => {
  localStorage.setItem(MOBILE_MODEL_STORAGE_KEY, "obsolete-model");
  const fetcher = vi.fn((url: unknown, _init?: RequestInit) => {
    if (modelRequest(url)) return Promise.resolve(json({ data: catalog }));
    if (String(url).endsWith("/chat/completions")) return Promise.resolve(doneResponse("已完成"));
    return Promise.resolve(json({ code: "0", data: { total: 0, models: [] } }));
  });
  vi.stubGlobal("fetch", fetcher);
  render(<MobileChat apiKey="test-key" onBack={() => {}} />);
  await screen.findByText("custom-chat");
  expect(screen.getByRole("form", { name: "问答输入" }).contains(screen.getByRole("button", { name: "问答模型" }))).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: "问答模型" }));
  expect(screen.queryByRole("option", { name: "image-model" })).toBeNull();
  fireEvent.change(screen.getByRole("searchbox", { name: "搜索模型" }), { target: { value: "GEMINI" } });
  expect(screen.getAllByRole("option")).toHaveLength(1);
  fireEvent.click(screen.getByRole("option", { name: "gemini-test" }));
  await enterQuestion();
  await screen.findByText("已完成");
  const chatCalls = fetcher.mock.calls.filter(([url, init]) =>
    String(url).endsWith("/chat/completions") && init?.method === "POST");
  expect(chatCalls).toHaveLength(1);
  expect(JSON.parse(String(chatCalls[0][1]?.body)).model).toBe("gemini-test");
  expect(localStorage.getItem(MOBILE_MODEL_STORAGE_KEY)).toBe("gemini-test");
});

it("offers camera and photo-library actions from the image button", async () => {
  vi.stubGlobal("fetch", vi.fn().mockResolvedValue(json({ data: catalog })));
  render(<MobileChat apiKey="test-key" onBack={() => {}} />);
  await screen.findByText("custom-chat");
  fireEvent.click(screen.getByRole("button", { name: "添加附件" }));
  expect(screen.getByRole("dialog", { name: "添加附件" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "拍照" })).toBeTruthy();
  expect(screen.getByRole("button", { name: "从相册选择" })).toBeTruthy();
  expect(document.querySelector('input[aria-label="拍照"]')?.getAttribute("capture")).toBe("environment");
  fireEvent.click(screen.getByRole("button", { name: "取消" }));
  expect(screen.queryByRole("dialog", { name: "添加附件" })).toBeNull();
});

it("focuses an editable starter and protects the restored draft without sending", async () => {
  const fetcher = vi.fn(async (_url: unknown) => json({ data: catalog }));
  vi.stubGlobal("fetch", fetcher);
  const view = render(<MobileChat apiKey="test-key" onBack={() => {}} />);
  await screen.findByText("custom-chat");
  fireEvent.click(screen.getByRole("button", { name: "帮我做个计划" }));
  const input = screen.getByRole<HTMLTextAreaElement>("textbox");
  expect(document.activeElement).toBe(input);
  expect(input.value).toContain("目标是：");
  const draft = input.value + "周末去杭州";
  fireEvent.change(input, { target: { value: draft } });
  view.unmount();
  render(<MobileChat apiKey="test-key" onBack={() => {}} />);
  await screen.findByText("custom-chat");
  expect(screen.getByRole<HTMLTextAreaElement>("textbox").value).toBe(draft);
  expect(screen.queryByRole("group", { name: "常用任务" })).toBeNull();
  expect(fetcher.mock.calls.some(([url]) => String(url).endsWith("/chat/completions"))).toBe(false);
});

it("switches from follow-ups to image questions and retains the selected image", async () => {
  const fetcher = vi.fn(async (url: unknown) => modelRequest(url) ? json({ data: catalog }) : doneResponse("回答内容"));
  vi.stubGlobal("fetch", fetcher);
  render(<MobileChat apiKey="test-key" onBack={() => {}} />);
  await enterQuestion();
  fireEvent.click(await screen.findByRole("button", { name: "举个例子" }));
  const input = screen.getByRole<HTMLTextAreaElement>("textbox");
  expect(input.value).toBe("举个例子");
  fireEvent.change(input, { target: { value: "" } });
  const image = new File(["photo"], "photo.png", { type: "image/png" });
  fireEvent.change(screen.getByLabelText("附加照片或视频"), { target: { files: [image] } });
  const explain = await screen.findByRole("button", { name: "解释这张图" });
  expect(screen.queryByRole("group", { name: "继续追问" })).toBeNull();
  fireEvent.click(explain);
  expect(input.value).toBe("解释这张图");
  expect(screen.getByRole("button", { name: "移除图片" })).toBeTruthy();
  expect(fetcher.mock.calls.filter(([url]) => String(url).endsWith("/chat/completions"))).toHaveLength(1);
});

it("does not send an unavailable fallback model and reloads a failed catalog without losing input", async () => {
  const fetcher = vi.fn().mockResolvedValueOnce(new Response("", { status: 503 })).mockResolvedValueOnce(json({ data: catalog }));
  vi.stubGlobal("fetch", fetcher);
  render(<MobileChat apiKey="test-key" onBack={() => {}} />);
  fireEvent.change(screen.getByRole("textbox"), { target: { value: "先写下问题" } });
  await screen.findByText("请求失败（503）");
  expect((screen.getByRole("button", { name: "发送" }) as HTMLButtonElement).disabled).toBe(true);
  fireEvent.click(screen.getByRole("button", { name: "重新加载模型" }));
  await screen.findByText("custom-chat");
  expect((screen.getByRole("textbox") as HTMLTextAreaElement).value).toBe("先写下问题");
  expect((screen.getByRole("button", { name: "发送" }) as HTMLButtonElement).disabled).toBe(false);
});

it("explains model network failures, keeps settings accessible, and preserves the draft on retry", async () => {
  const fetcher = vi.fn().mockRejectedValueOnce(new TypeError("Failed to fetch"))
    .mockResolvedValueOnce(json({ data: catalog }));
  const onSettings = vi.fn();
  vi.stubGlobal("fetch", fetcher);
  render(<MobileChat apiKey="test-key" onBack={() => {}} onSettings={onSettings} />);
  fireEvent.change(screen.getByRole("textbox"), { target: { value: "你好" } });
  await screen.findByText("无法连接服务，请检查网络后重试。");
  const settings = screen.getByRole("button", { name: "设置" });
  expect(settings.textContent).toBe("");
  fireEvent.click(settings);
  expect(onSettings).toHaveBeenCalledOnce();
  fireEvent.click(screen.getByRole("button", { name: "重新加载模型" }));
  await screen.findByText("custom-chat");
  expect(screen.getByRole<HTMLTextAreaElement>("textbox").value).toBe("你好");
  expect(screen.getByRole<HTMLButtonElement>("button", { name: "发送" }).disabled).toBe(false);
});

it("restores an unsent draft after returning from remote mode and clears it only after accepting send", async () => {
  const fetcher = vi.fn((url: unknown) => Promise.resolve(modelRequest(url) ? json({ data: catalog }) : doneResponse("完成")));
  vi.stubGlobal("fetch", fetcher);
  const view = render(<MobileChat apiKey="test-key" onBack={() => {}} />);
  await screen.findByText("custom-chat");
  fireEvent.change(screen.getByRole("textbox"), { target: { value: "还没写完的详细要求\n保留换行" } });
  view.unmount();
  render(<MobileChat apiKey="test-key" onBack={() => {}} />);
  await screen.findByText("custom-chat");
  expect(screen.getByRole<HTMLTextAreaElement>("textbox").value).toBe("还没写完的详细要求\n保留换行");
  fireEvent.click(screen.getByRole("button", { name: "发送" }));
  await screen.findByText("完成");
  expect(localStorage.getItem("miniq.draft.mobile-chat")).toBeNull();
});

it("lets the phone Return key insert a newline and sends with the visible button", async () => {
  vi.stubGlobal("matchMedia", () => ({ matches: true, addEventListener: vi.fn(), removeEventListener: vi.fn() }));
  const fetcher = vi.fn((url: unknown, _init?: RequestInit) => Promise.resolve(modelRequest(url) ? json({ data: catalog }) : doneResponse("完成")));
  vi.stubGlobal("fetch", fetcher);
  render(<MobileChat apiKey="test-key" onBack={() => {}} />);
  await screen.findByText("custom-chat");
  const input = screen.getByRole<HTMLTextAreaElement>("textbox");
  fireEvent.change(input, { target: { value: "第一行第二行" } });
  input.setSelectionRange(3, 3);
  fireEvent.keyDown(input, { key: "Enter" });
  expect(input.value).toBe("第一行\n第二行");
  expect(fetcher).toHaveBeenCalledTimes(1);
  expect(screen.getByText("回车换行，点击发送按钮")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "发送" }));
  await screen.findByText("完成");
  const request = fetcher.mock.calls.find(([url]) => !modelRequest(url))?.[1];
  expect(JSON.parse(request?.body as string).messages).toEqual([{ role: "user", content: "第一行\n第二行" }]);
});

it("keeps a partial answer after network EOF and retries the same question without duplicating it", async () => {
  let request = 0;
  const fetcher = vi.fn((url: unknown, _init?: RequestInit) => Promise.resolve(modelRequest(url) ? json({ data: catalog })
    : ++request === 1 ? new Response('data: {"choices":[{"delta":{"content":"部分答案"}}]}\n\n') : doneResponse("完整答案")));
  vi.stubGlobal("fetch", fetcher);
  render(<MobileChat apiKey="test-key" onBack={() => {}} />);
  await enterQuestion();
  await screen.findByText(/连接在回答完成前中断/);
  expect(screen.getByText("部分答案")).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "重新回答" }));
  await screen.findByText("完整答案");
  const requests = fetcher.mock.calls.filter(([url]) => !modelRequest(url)).map(([, init]) => JSON.parse(init?.body as string));
  expect(requests.map((body) => body.messages)).toEqual([
    [{ role: "user", content: "原问题" }], [{ role: "user", content: "原问题" }],
  ]);
  expect(screen.getAllByText("原问题")).toHaveLength(1);
});

it("does not send Enter while the Chinese input method is composing", async () => {
  const fetcher = vi.fn((url: unknown) => Promise.resolve(modelRequest(url) ? json({ data: catalog }) : doneResponse("回答")));
  vi.stubGlobal("fetch", fetcher);
  render(<MobileChat apiKey="test-key" onBack={() => {}} />);
  await screen.findByText("custom-chat");
  const input = screen.getByRole("textbox");
  fireEvent.change(input, { target: { value: "中文候选词" } });
  fireEvent.keyDown(input, { key: "Enter", isComposing: true });
  expect(fetcher).toHaveBeenCalledTimes(1);
  expect((input as HTMLTextAreaElement).value).toBe("中文候选词");
  fireEvent.keyDown(input, { key: "Enter" });
  await screen.findByText("回答");
  expect(fetcher).toHaveBeenCalledTimes(2);
});

it.each([{}, { ctrlKey: true }])("inserts a newline at the selection with Shift+Enter and sends the full draft with Enter: %j", async (sendModifier) => {
  const fetcher = vi.fn((url: unknown, _init?: RequestInit) => Promise.resolve(modelRequest(url) ? json({ data: catalog }) : doneResponse("回答")));
  vi.stubGlobal("fetch", fetcher);
  render(<MobileChat apiKey="test-key" onBack={() => {}} />);
  await screen.findByText("custom-chat");
  const input = screen.getByRole("textbox") as HTMLTextAreaElement;
  const hint = screen.getByText("Enter 发送，Shift＋Enter 换行");
  expect(input.getAttribute("aria-describedby")).toBe(hint.id);
  fireEvent.change(input, { target: { value: "第一行替换第二行" } });
  input.setSelectionRange(3, 5);
  fireEvent.keyDown(input, { key: "Enter", shiftKey: true });
  expect(input.value).toBe("第一行\n第二行");
  expect(fetcher).toHaveBeenCalledTimes(1);
  expect(screen.getByText(hint.textContent!)).toBe(hint);
  await waitFor(() => {
    expect(input.selectionStart).toBe(4);
    expect(input.selectionEnd).toBe(4);
  });
  fireEvent.keyDown(input, { key: "Enter", ...sendModifier });
  await screen.findByText("回答");
  const request = fetcher.mock.calls.find(([url]) => !modelRequest(url))?.[1];
  expect(JSON.parse(request?.body as string).messages).toEqual([{ role: "user", content: "第一行\n第二行" }]);
  expect(input.value).toBe("");
});

it.each([
  { shiftKey: true, isComposing: true },
  { shiftKey: true, keyCode: 229 },
  { ctrlKey: true, isComposing: true },
  { ctrlKey: true, keyCode: 229 },
])("does not insert or send modified Enter during IME composition: %j", async (composition) => {
  const fetcher = vi.fn((url: unknown) => Promise.resolve(modelRequest(url) ? json({ data: catalog }) : doneResponse("回答")));
  vi.stubGlobal("fetch", fetcher);
  render(<MobileChat apiKey="test-key" onBack={() => {}} />);
  await screen.findByText("custom-chat");
  const input = screen.getByRole("textbox") as HTMLTextAreaElement;
  fireEvent.change(input, { target: { value: "中文候选词" } });
  input.setSelectionRange(2, 2);
  fireEvent.keyDown(input, { key: "Enter", ...composition });
  expect(input.value).toBe("中文候选词");
  expect(fetcher).toHaveBeenCalledTimes(1);
});

it.each(["failed", "interrupted"])("preserves the %s partial answer when the user asks to continue", async (status) => {
  const streaming = controlledResponse();
  let request = 0;
  const fetcher = vi.fn((url: unknown, _init?: RequestInit) => Promise.resolve(modelRequest(url) ? json({ data: catalog })
    : ++request === 1 ? streaming.response : doneResponse("接着完成")));
  vi.stubGlobal("fetch", fetcher);
  render(<MobileChat apiKey="test-key" onBack={() => {}} />);
  await enterQuestion("写一份长方案");
  await act(async () => { streaming.push({ choices: [{ delta: { content: "第一部分已写好" } }] }); });
  await screen.findByText("第一部分已写好");
  if (status === "failed") await act(async () => { streaming.close(); });
  else fireEvent.click(screen.getByRole("button", { name: "停止" }));
  await screen.findByRole("button", { name: "重新回答" });
  await enterQuestion("继续");
  await screen.findByText("接着完成");
  const last = fetcher.mock.calls.filter(([url]) => !modelRequest(url)).at(-1)?.[1];
  expect(JSON.parse(last?.body as string).messages).toEqual([
    { role: "user", content: "写一份长方案" },
    { role: "assistant", content: "第一部分已写好" },
    { role: "user", content: "继续" },
  ]);
});

it("does not steal the user's scroll or rewrite history for every streaming chunk", async () => {
  const streaming = controlledResponse();
  vi.stubGlobal("fetch", vi.fn((url: unknown) => Promise.resolve(modelRequest(url) ? json({ data: catalog }) : streaming.response)));
  const writes = vi.spyOn(Storage.prototype, "setItem");
  render(<MobileChat apiKey="test-key" onBack={() => {}} />);
  const feed = screen.getByRole("region", { name: "问答记录" });
  Object.defineProperties(feed, { scrollHeight: { configurable: true, value: 1000 }, clientHeight: { configurable: true, value: 300 } });
  await enterQuestion();
  fireEvent.touchStart(feed, { touches: [{ clientY: 200 }] });
  feed.scrollTop = 100;
  fireEvent.scroll(feed);
  await act(async () => { streaming.push({ choices: [{ delta: { content: "流式内容" } }] }); });
  await screen.findByText("流式内容");
  expect(feed.scrollTop).toBe(100);
  expect(writes.mock.calls.filter(([key]) => key === MOBILE_CHAT_STORAGE_KEY)).toHaveLength(0);
  fireEvent.click(screen.getByRole("button", { name: "查看最新内容" }));
  expect(feed.scrollTop).toBe(1000);
  await act(async () => { streaming.push({ choices: [{ finish_reason: "stop" }] }); });
  await waitFor(() => expect(writes.mock.calls.filter(([key]) => key === MOBILE_CHAT_STORAGE_KEY)).toHaveLength(1));
});

it("aborts the request when leaving chat and saves the partial answer for the next key", async () => {
  const streaming = controlledResponse();
  const fetcher = vi.fn((url: unknown, _init?: RequestInit) => Promise.resolve(modelRequest(url) ? json({ data: catalog }) : streaming.response));
  vi.stubGlobal("fetch", fetcher);
  const view = render(<MobileChat apiKey="first-key" onBack={() => {}} />);
  await enterQuestion();
  await act(async () => { streaming.push({ choices: [{ delta: { content: "已收到的内容" } }] }); });
  await screen.findByText("已收到的内容");
  const init = fetcher.mock.calls.find(([url]) => !modelRequest(url))?.[1];
  view.unmount();
  expect(init?.signal?.aborted).toBe(true);
  await waitFor(() => expect(streaming.cancel).toHaveBeenCalledOnce());
  render(<MobileChat apiKey="second-key" onBack={() => {}} />);
  expect(screen.getByText("已收到的内容")).toBeTruthy();
  expect(screen.getByText("已停止，收到的内容已保留")).toBeTruthy();
});

it.each(["pagehide", "visibilitychange"])("checkpoints on %s without stopping or altering the live answer", async (eventName) => {
  const streaming = controlledResponse();
  const fetcher = vi.fn((url: unknown, _init?: RequestInit) => Promise.resolve(modelRequest(url) ? json({ data: catalog }) : streaming.response));
  vi.stubGlobal("fetch", fetcher);
  render(<MobileChat apiKey="test-key" onBack={() => {}} />);
  await enterQuestion();
  await act(async () => { streaming.push({ choices: [{ delta: { content: "切后台前" } }] }); });
  if (eventName === "visibilitychange") {
    vi.spyOn(document, "visibilityState", "get").mockReturnValue("hidden");
    fireEvent(document, new Event(eventName));
  } else {
    fireEvent(window, new Event(eventName));
  }
  expect(JSON.parse(localStorage.getItem(MOBILE_CHAT_STORAGE_KEY) ?? "[]").at(-1))
    .toEqual(expect.objectContaining({ role: "assistant", content: "切后台前", status: "interrupted" }));
  expect(fetcher.mock.calls.find(([url]) => !modelRequest(url))?.[1]?.signal?.aborted).toBe(false);
  expect(streaming.cancel).not.toHaveBeenCalled();
  expect(screen.getByRole("button", { name: "停止" })).toBeTruthy();
  expect(screen.queryByText("已停止，收到的内容已保留")).toBeNull();
  await act(async () => { streaming.push({ choices: [{ delta: { content: "，回来后继续" }, finish_reason: "stop" }] }); });
  await screen.findByText("切后台前，回来后继续");
  expect(JSON.parse(localStorage.getItem(MOBILE_CHAT_STORAGE_KEY) ?? "[]").at(-1))
    .toEqual(expect.objectContaining({ role: "assistant", content: "切后台前，回来后继续" }));
  expect(JSON.parse(localStorage.getItem(MOBILE_CHAT_STORAGE_KEY) ?? "[]").at(-1)).not.toHaveProperty("status");
});

it("reveals older history with upward wheel gestures in a short viewport without dropping stored messages", async () => {
  const history = Array.from({ length: 80 }, (_, index) => ({ role: index % 2 ? "assistant" : "user", content: `消息 ${index}` }));
  localStorage.setItem(MOBILE_CHAT_STORAGE_KEY, JSON.stringify(history));
  vi.stubGlobal("fetch", vi.fn().mockResolvedValue(json({ data: catalog })));
  render(<MobileChat apiKey="test-key" onBack={() => {}} />);
  expect(screen.queryByText("消息 0")).toBeNull();
  expect(screen.getByText("消息 79")).toBeTruthy();
  expect(screen.queryByRole("button", { name: /加载更早的消息/ })).toBeNull();
  await act(async () => { fireEvent.wheel(screen.getByRole("region", { name: "问答记录" }), { deltaY: -100 }); });
  await act(async () => { fireEvent.wheel(screen.getByRole("region", { name: "问答记录" }), { deltaY: -100 }); });
  expect(screen.getByText("消息 0")).toBeTruthy();
  expect(JSON.parse(localStorage.getItem(MOBILE_CHAT_STORAGE_KEY) ?? "[]")).toHaveLength(80);
  await screen.findByText("custom-chat");
});

it("auto expands one page near the top, anchors the visible row and stops at the beginning", async () => {
  const history = Array.from({ length: 80 }, (_, index) => ({ role: "user", content: `历史 ${index}` }));
  localStorage.setItem(MOBILE_CHAT_STORAGE_KEY, JSON.stringify(history));
  vi.stubGlobal("fetch", vi.fn().mockResolvedValue(json({ data: catalog })));
  vi.spyOn(Element.prototype, "scrollHeight", "get").mockImplementation(function (this: Element) {
    return this.querySelectorAll(".mobile-chat-message").length * 100;
  });
  vi.spyOn(Element.prototype, "clientHeight", "get").mockReturnValue(300);
  vi.spyOn(Element.prototype, "getBoundingClientRect").mockImplementation(function (this: Element) {
    const feed = this.closest(".mobile-chat-feed");
    const row = this.matches(".mobile-chat-message");
    const index = feed ? Array.from(feed.querySelectorAll(".mobile-chat-message")).indexOf(this) : 0;
    const top = row ? index * 100 - (feed?.scrollTop ?? 0) : 0;
    const height = row ? 100 : 300;
    return { x: 0, y: top, top, bottom: top + height, left: 0, right: 400, width: 400, height, toJSON() {} };
  });
  render(<MobileChat apiKey="test-key" onBack={() => {}} />);
  await screen.findByText("custom-chat");
  const feed = screen.getByRole("region", { name: "问答记录" });
  expect(feed.querySelectorAll("article")).toHaveLength(30);
  fireEvent.scroll(feed, { target: { scrollTop: 2700 } });
  expect(feed.querySelectorAll("article")).toHaveLength(30);
  await act(async () => {
    fireEvent.scroll(feed, { target: { scrollTop: 250 } });
    fireEvent.scroll(feed);
    fireEvent.scroll(feed);
  });
  expect(feed.querySelectorAll("article")).toHaveLength(60);
  expect(feed.scrollTop).toBe(3250);
  fireEvent.scroll(feed);
  expect(feed.querySelectorAll("article")).toHaveLength(60);
  await act(async () => { fireEvent.scroll(feed, { target: { scrollTop: 40 } }); });
  expect(feed.querySelectorAll("article")).toHaveLength(80);
  expect(feed.scrollTop).toBe(2040);
  fireEvent.scroll(feed, { target: { scrollTop: 0 } });
  expect(screen.queryByRole("button", { name: /加载更早的消息/ })).toBeNull();
  expect(JSON.parse(localStorage.getItem(MOBILE_CHAT_STORAGE_KEY) ?? "[]")).toHaveLength(80);
});

it("keeps expanded rows when sending new messages and deleting the first visible row", async () => {
  const history = Array.from({ length: 80 }, (_, index) => ({ role: "user", content: `旧消息 ${index}` }));
  localStorage.setItem(MOBILE_CHAT_STORAGE_KEY, JSON.stringify(history));
  vi.stubGlobal("fetch", vi.fn((url: unknown) => Promise.resolve(modelRequest(url) ? json({ data: catalog }) : doneResponse("新回答"))));
  render(<MobileChat apiKey="test-key" onBack={() => {}} />);
  await act(async () => { fireEvent.wheel(screen.getByRole("region", { name: "问答记录" }), { deltaY: -100 }); });
  await enterQuestion("新问题");
  await screen.findByText("新回答");
  expect(screen.getByText("旧消息 20")).toBeTruthy();
  const row = screen.getByText("旧消息 20").closest("article")!;
  fireEvent.click(row.querySelector("button[aria-expanded]")!);
  fireEvent.click(screen.getByRole("button", { name: "确认删除" }));
  expect(screen.getByText("旧消息 21")).toBeTruthy();
  expect(screen.getByText("旧消息 79")).toBeTruthy();
  expect(screen.getByRole("region", { name: "问答记录" }).querySelectorAll("article")).toHaveLength(61);
});

it("keeps original history and drafts separate and sends only explicitly saved memory across chats", async () => {
  const requests: string[] = [];
  vi.stubGlobal("fetch", async (url: unknown, init?: RequestInit) => {
    if (modelRequest(url)) return json({ data: catalog });
    if (String(url).endsWith("/chat/completions")) {
      requests.push(String(init?.body));
      return doneResponse(`完成第${requests.length}次`);
    }
    return json({});
  });
  localStorage.setItem(MOBILE_CHAT_STORAGE_KEY, JSON.stringify([{ role: "user", content: "旧话题" }]));
  const click = (name: string) => fireEvent.click(screen.getByRole("button", { name }));
  const input = () => screen.getByRole<HTMLTextAreaElement>("textbox", { name: "输入问题或任务" });
  const view = render(<MobileChat apiKey="test-key" onBack={() => {}} />);
  await screen.findByText("custom-chat");
  fireEvent.change(input(), { target: { value: "没写完" } });
  click("对话与助手");
  click("记忆");
  fireEvent.change(screen.getByLabelText("个人记忆"), { target: { value: "偏好简短回答" } });
  click("保存记忆");
  click("对话");
  click("新建对话");
  expect(input().value).toBe("");
  await enterQuestion("新话题");
  await screen.findByText("完成第1次");
  expect(requests[0]).toContain("偏好简短回答");
  expect(requests[0]).not.toContain("旧话题");
  view.unmount();
  render(<MobileChat apiKey="test-key" onBack={() => {}} />);
  expect(screen.getByText("完成第1次")).toBeTruthy();
  click("对话与助手");
  click("重命名：新话题");
  fireEvent.change(screen.getByLabelText("对话名称"), { target: { value: "我的计划" } });
  click("保存");
  click("记忆");
  click("清除记忆");
  click("对话");
  click("旧话题");
  expect(input().value).toBe("没写完");
  await enterQuestion("继续");
  await screen.findByText("完成第2次");
  expect(requests[1]).toContain("旧话题");
  expect(requests[1]).not.toMatch(/偏好简短回答|新话题/);
  click("对话与助手");
  click("删除对话：我的计划");
  click("确认删除");
  expect(screen.queryByText("我的计划")).toBeNull();
  expect(JSON.stringify(localStorage)).not.toMatch(/偏好简短回答|新话题/);
});
