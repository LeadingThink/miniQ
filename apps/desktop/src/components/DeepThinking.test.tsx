// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { DeepThinking } from "./DeepThinking";

afterEach(cleanup);

it("renders markdown inside DeepThinking instead of exposing raw asterisks", () => {
  render(<DeepThinking text={"**Checking TurnSummaryStatus test types**\n\n确认详情"} streaming />);
  const region = screen.getByRole("region", { name: "思考内容" });
  expect(region.textContent).not.toContain("**");
  expect(region.querySelector("strong")?.textContent).toBe("Checking TurnSummaryStatus test types");
});

it("mounts markdown content lazily when collapsed history thinking is opened", () => {
  const { container } = render(<DeepThinking text="**核对发布版本**" />);
  const toggle = screen.getByRole("button", { name: "深度思考" });
  expect(toggle.getAttribute("aria-expanded")).toBe("false");
  expect(container.querySelector(".deep-thinking-content")?.textContent).toBe("");
  fireEvent.click(toggle);
  const region = screen.getByRole("region", { name: "思考内容" });
  expect(region.querySelector("strong")?.textContent).toBe("核对发布版本");
});
