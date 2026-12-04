// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { InteractiveChart } from "./InteractiveChart";

afterEach(cleanup);

it("updates the plotted line and numeric readout from a keyboard-accessible slider", () => {
  render(<InteractiveChart title="导数" source={JSON.stringify({
    parameter: { label: "步长 h", values: [0.01, 1.2] }, x: [0, 3], y: [0, 6],
    series: [{ label: "割线", frames: [[[1, 1], [1.01, 1.0201]], [[1, 1], [2.2, 4.84]]] }],
    readouts: [{ label: "斜率", values: [2.01, 3.2] }],
  })} />);
  expect(screen.getByText("3.20")).toBeTruthy();
  const chart = screen.getByRole("img", { name: "导数" });
  const original = chart.querySelector("polyline")?.getAttribute("points");
  fireEvent.change(screen.getByRole("slider", { name: "步长 h" }), { target: { value: "0" } });
  expect(screen.getByText("2.01")).toBeTruthy();
  expect(chart.querySelector("polyline")?.getAttribute("points")).not.toBe(original);
  fireEvent.click(screen.getByRole("button", { name: "重置" }));
  expect(screen.getByText("3.20")).toBeTruthy();
});

it("leaves HTML text inert", () => {
  const {container} = render(<InteractiveChart title="invalid" source={'<script>window.untrusted = true</script>'} />);
  expect(screen.getByRole("alert")).toBeTruthy();
  expect(container.querySelector("script, iframe")).toBeNull();
});
