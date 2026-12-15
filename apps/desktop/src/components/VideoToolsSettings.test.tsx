// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { RpcClient } from "../rpc";
import { VideoToolsSettings } from "./VideoToolsSettings";

const ready = { state: "ready", version: "7.0.2" };
const installed = { installing: false, ffmpeg: ready, ffprobe: ready };

afterEach(() => {
  cleanup();
  vi.useRealTimers();
});

it("updates when background installation finishes and stops polling", async () => {
  vi.useFakeTimers();
  const call = vi.fn().mockResolvedValueOnce({ installing: true }).mockResolvedValue(installed);
  await act(async () => { render(<VideoToolsSettings client={{ call } as unknown as RpcClient} />); });
  expect(screen.getByRole("status").textContent).toContain("正在后台安装");
  await act(() => vi.advanceTimersByTimeAsync(3000));
  expect(screen.getAllByText("已安装")).toHaveLength(2);
  expect(screen.getAllByText("7.0.2")).toHaveLength(2);
  await act(() => vi.advanceTimersByTimeAsync(10000));
  expect(call).toHaveBeenCalledTimes(2);
});

it("distinguishes a failed check from missing or unusable tools and supports retry", async () => {
  const call = vi.fn().mockRejectedValueOnce(new Error("disconnected"))
    .mockResolvedValueOnce({ installing: false, ffmpeg: { state: "unusable" }, ffprobe: { state: "missing" } })
    .mockResolvedValueOnce({ ...installed, ffprobe: { state: "missing" } });
  render(<VideoToolsSettings client={{ call } as unknown as RpcClient} />);
  await screen.findByText(/暂时无法获取安装状态/);
  expect(screen.queryByText("未安装")).toBeNull();
  const refresh = screen.getByRole("button", { name: "重新检测" });
  fireEvent.click(refresh);
  await screen.findByText("无法运行");
  expect(screen.getByText("未安装")).toBeTruthy();
  fireEvent.click(refresh);
  await screen.findByText("已安装");
  expect(screen.getByText("未安装")).toBeTruthy();
  expect(screen.getByRole("status").textContent).not.toContain("工具已就绪");
});
