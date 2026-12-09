// @vitest-environment jsdom
import { readFileSync } from "node:fs";
import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { ReasoningEffortSlider } from "./ReasoningEffortSlider";

afterEach(cleanup);

it.each(["before", "after"])(
  "keeps effort labels centered when pressed with global styles loaded %s component styles",
  (order) => {
    const baseCss = readFileSync("src/styles/base.css", "utf8");
    const sliderCss = readFileSync("src/components/ReasoningEffortSlider.css", "utf8");
    const activeRule = baseCss.match(/button:active:not\(:disabled\)\s*\{[^}]+\}/)?.[0];
    expect(activeRule).toBeTruthy();
    // jsdom has no physical press state. An attribute has the same specificity
    // as :active, so exercise the real declarations and their cascade together.
    const pressedCss = activeRule!.replace(":active", "[data-test-active]");
    const styles = document.createElement("style");
    styles.textContent = order === "before"
      ? `${pressedCss}\n${sliderCss}`
      : `${sliderCss}\n${pressedCss}`;
    document.head.append(styles);
    try {
      render(
        <ReasoningEffortSlider
          options={["minimal", "low", "medium", "high", "xhigh", "max"]}
          value={null}
          disabled={false}
          onChange={() => undefined}
        />,
      );
      for (const button of screen.getAllByRole("button")) {
        const resting = getComputedStyle(button);
        expect(resting.translate).toBe("-50%");
        const left = resting.left;
        button.setAttribute("data-test-active", "");
        const pressed = getComputedStyle(button);
        expect(pressed.transform).toBe("scale(0.98)");
        expect(pressed.translate).toBe(resting.translate);
        expect(pressed.left).toBe(left);
        button.removeAttribute("data-test-active");
        expect(getComputedStyle(button).translate).toBe(resting.translate);
      }
    } finally {
      styles.remove();
    }
  },
);
