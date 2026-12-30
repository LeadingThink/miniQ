// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { getFontSize, initializeFontScale } from "../fontScale";
import { FontScaleControl } from "./FontScaleControl";

beforeEach(() => {
  localStorage.clear();
  initializeFontScale();
});
afterEach(cleanup);

describe("font scale control", () => {
  it("accepts and persists a decimal interface font size", () => {
    render(<FontScaleControl />);
    const input = screen.getByRole("spinbutton", { name: "界面字号" }) as HTMLInputElement;

    expect(input.step).toBe("0.1");
    fireEvent.change(input, { target: { value: "15.5" } });
    expect(input.value).toBe("15.5");
    fireEvent.blur(input);

    expect(getFontSize()).toBe(15.5);
    expect(document.documentElement.style.getPropertyValue("--interface-font-size")).toBe("15.5px");
    expect(input.value).toBe("15.5");
  });
});
