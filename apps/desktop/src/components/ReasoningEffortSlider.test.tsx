// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { useState } from "react";
import type { ReasoningEffort } from "../modelSelection";
import { ReasoningEffortSlider } from "./ReasoningEffortSlider";

afterEach(cleanup);

it("keeps default distinct from no reasoning and maps each stop to its supported effort", () => {
  const onChange = vi.fn();
  function Picker() {
    const [value, setValue] = useState<ReasoningEffort | null>(null);
    return <ReasoningEffortSlider options={["none", "low", "high"]} value={value} disabled={false} onChange={(effort) => {
      setValue(effort);
      onChange(effort);
    }} />;
  }
  render(<Picker />);
  const slider = screen.getByRole<HTMLInputElement>("slider", { name: "思考强度" });
  expect(slider.min).toBe("0");
  expect(slider.max).toBe("3");
  expect(slider.step).toBe("1");
  expect(slider.getAttribute("aria-valuetext")).toBe("默认");
  for (const [index, effort] of [null, "none", "low", "high"].entries()) {
    fireEvent.change(slider, { target: { value: String(index) } });
    if (index > 0) expect(onChange).toHaveBeenLastCalledWith(effort);
  }
  fireEvent.change(slider, { target: { value: "0" } });
  expect(onChange).toHaveBeenLastCalledWith(null);
  expect(screen.queryByRole("button", { name: "中" })).toBeNull();
});

it("reflects changes to the chosen model's supported levels and current value", () => {
  const onChange = vi.fn();
  const view = render(<ReasoningEffortSlider options={["low", "medium", "high", "xhigh"]} value="high" disabled={false} onChange={onChange} />);
  const slider = screen.getByRole<HTMLInputElement>("slider", { name: "思考强度" });
  expect(slider.value).toBe("3");
  expect(slider.getAttribute("aria-valuetext")).toBe("高");
  fireEvent.click(screen.getByRole("button", { name: "很高" }));
  expect(onChange).toHaveBeenLastCalledWith("xhigh");
  view.rerender(<ReasoningEffortSlider options={["low", "high"]} value={null} disabled={false} onChange={onChange} />);
  expect(slider.value).toBe("0");
  expect(slider.max).toBe("2");
  expect(slider.getAttribute("aria-valuetext")).toBe("默认");
  expect(screen.queryByRole("button", { name: "很高" })).toBeNull();
});

it("disables dragging and label selection while settings are pending", () => {
  const onChange = vi.fn();
  render(<ReasoningEffortSlider options={["high"]} value={null} disabled onChange={onChange} />);
  expect(screen.getByRole<HTMLInputElement>("slider").disabled).toBe(true);
  for (const button of screen.getAllByRole<HTMLButtonElement>("button")) {
    expect(button.disabled).toBe(true);
    fireEvent.click(button);
  }
  expect(onChange).not.toHaveBeenCalled();
});
