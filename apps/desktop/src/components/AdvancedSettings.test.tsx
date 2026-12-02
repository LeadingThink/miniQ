// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import type { RpcClient } from "../rpc";
import { AdvancedSettings } from "./AdvancedSettings";

afterEach(cleanup);

it("loads and saves advanced agent and question preferences", async () => {
  const call = vi.fn().mockImplementation((method: string) => Promise.resolve(
    method === "settings.get" ? {
      agentPreferences: { maxSubagents: 12 },
      questionPreferences: { autoContinueEnabled: true, questionTimeoutMinutes: 10 },
    } : {},
  ));
  const client = { call } as unknown as RpcClient;
  const onClose = vi.fn();
  render(<AdvancedSettings client={client} onClose={onClose} />);

  const input = await screen.findByRole<HTMLInputElement>("spinbutton", { name: /最多子 Agent 数量/ });
  await waitFor(() => expect(input.value).toBe("12"));
  expect(input.min).toBe("1");
  expect(input.max).toBe("32");
  const timeout = screen.getByRole<HTMLInputElement>("spinbutton", { name: /自动继续等待时间/ });
  expect(timeout.value).toBe("10");
  expect(timeout.min).toBe("3");
  expect(timeout.max).toBe("30");

  fireEvent.change(input, { target: { value: "16" } });
  fireEvent.change(timeout, { target: { value: "5" } });
  fireEvent.click(screen.getByRole("button", { name: "保存" }));
  await waitFor(() => expect(call).toHaveBeenCalledWith(
    "settings.update",
    {
      agentPreferences: { maxSubagents: 16 },
      questionPreferences: { autoContinueEnabled: true, questionTimeoutMinutes: 5 },
    },
  ));
  expect(onClose).toHaveBeenCalledOnce();
});

it("keeps the last valid values when numbers are outside their supported ranges", async () => {
  const call = vi.fn().mockResolvedValue({
    agentPreferences: { maxSubagents: 8 },
    questionPreferences: { autoContinueEnabled: true, questionTimeoutMinutes: 3 },
  });
  render(<AdvancedSettings client={{ call } as unknown as RpcClient} onClose={vi.fn()} />);
  const input = await screen.findByRole<HTMLInputElement>("spinbutton", { name: /最多子 Agent 数量/ });
  await waitFor(() => expect(input.disabled).toBe(false));

  fireEvent.change(input, { target: { value: "33" } });
  expect(input.value).toBe("8");
  const timeout = screen.getByRole<HTMLInputElement>("spinbutton", { name: /自动继续等待时间/ });
  fireEvent.change(timeout, { target: { value: "2" } });
  expect(timeout.value).toBe("3");
  fireEvent.change(timeout, { target: { value: "31" } });
  expect(timeout.value).toBe("3");
});

it("defaults to waiting indefinitely and only enables the timeout input after switching on", async () => {
  const call = vi.fn().mockResolvedValue({ questionPreferences: { questionTimeoutMinutes: 10 } });
  render(<AdvancedSettings client={{ call } as unknown as RpcClient} onClose={vi.fn()} />);
  const toggle = screen.getByRole<HTMLButtonElement>("switch", { name: /超时自动继续/ });
  await waitFor(() => expect(toggle.disabled).toBe(false));
  const timeout = screen.getByRole<HTMLInputElement>("spinbutton", { name: /自动继续等待时间/ });
  expect(toggle.getAttribute("aria-checked")).toBe("false");
  expect(toggle.classList.contains("ui-switch")).toBe(true);
  expect(toggle.parentElement?.querySelector("small")?.textContent).toMatch(/^默认关闭/);
  expect(timeout.disabled).toBe(true);
  fireEvent.click(toggle);
  expect(toggle.getAttribute("aria-checked")).toBe("true");
  expect(timeout.disabled).toBe(false);
  fireEvent.change(timeout, { target: { value: "30" } });
  fireEvent.click(toggle);
  expect(toggle.getAttribute("aria-checked")).toBe("false");
  expect(timeout.disabled).toBe(true);
  expect(timeout.value).toBe("30");
  fireEvent.click(screen.getByRole("button", { name: "保存" }));
  await waitFor(() => expect(call).toHaveBeenCalledWith("settings.update", {
    agentPreferences: { maxSubagents: 8 },
    questionPreferences: { autoContinueEnabled: false, questionTimeoutMinutes: 30 },
  }));
});