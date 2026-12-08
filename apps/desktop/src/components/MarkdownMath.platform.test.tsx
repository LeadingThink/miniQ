// @vitest-environment jsdom
import { createRequire } from "node:module";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { cleanup, render } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import { Md } from "./Md";
import { MobileChatRow } from "./MobileChatRow";
import { SharedMarkdown } from "./SharedMarkdown";

const require = createRequire(import.meta.url);
const katexCss = readFileSync(require.resolve("katex/dist/katex.css"), "utf8");
const formula = String.raw`T_{光学世界}^{线圈}=T_{光学世界}^{反光点刚体}T_{反光点刚体}^{线圈}`;
const content = String.raw`行内 \(p_{线圈}=p_{反光点刚体}+R_{反光点刚体}t\)。

\[${formula}\]

$$\frac{1}{\sqrt{1+x^2}}+\begin{bmatrix}1&2\\3&4\end{bmatrix}$$

完整的后文。`;

afterEach(() => { cleanup(); document.head.innerHTML = ""; });

describe("shared math capabilities across frontend entries", () => {
  it("loads CSS from the exact KaTeX version used by the Markdown plugin", () => {
    const pluginRequire = createRequire(require.resolve("rehype-katex"));
    const renderer = pluginRequire("katex/package.json") as { version: string };
    const stylesheet = require("katex/package.json") as { version: string };
    expect(stylesheet.version).toBe(renderer.version);
    expect(katexCss).toContain(`content: "${renderer.version}"`);
  });

  it.each([
    ["desktop / remote workbench", <Md>{content}</Md>],
    ["desktop / remote stream", <Md streaming>{content}</Md>],
    ["iOS / Android / mobile web chat", <MobileChatRow message={{ id: "math", role: "assistant", content }} active={false} onDelete={() => {}} />],
    ["iOS / Android / mobile web stream", <MobileChatRow message={{ id: "math", role: "assistant", content }} active onDelete={() => {}} />],
    ["public shared document", <SharedMarkdown>{content}</SharedMarkdown>],
  ])("lays out Chinese scripts, fractions and matrices in %s", (_entry, element) => {
    const style = document.createElement("style");
    style.textContent = katexCss;
    document.head.append(style);
    const { container } = render(element);
    expect(container.querySelectorAll(".katex")).toHaveLength(3);
    expect(container.querySelectorAll(".katex-display")).toHaveLength(2);
    expect(container.querySelector(".katex-error")).toBeNull();
    expect(container.querySelectorAll("annotation")[1]?.textContent).toBe(formula);
    expect(container.textContent).toContain("完整的后文。");

    const script = container.querySelector(".msupsub .size3")!;
    expect(script).toBeTruthy();
    expect(getComputedStyle(script).fontSize).toBe("0.7em");
    expect(getComputedStyle(container.querySelector(".frac-line")!).borderBottomStyle).toBe("solid");
    expect(getComputedStyle(container.querySelector(".vlist")!).display).toBe("table-cell");
    expect(container.querySelector(".mtable")).toBeTruthy();
  });

  it("keeps every term of a long display formula in a horizontal scroll container", () => {
    const style = document.createElement("style");
    style.textContent = readFileSync(resolve("src/styles/conversation.css"), "utf8");
    document.head.append(style);
    const expression = Array.from({ length: 100 }, (_, index) => `x_{${index}}`).join("+");
    const { container } = render(<Md>{`$$${expression}$$\n\n后文。`}</Md>);
    const display = container.querySelector(".katex-display")!;
    expect(display.querySelector("annotation")?.textContent).toBe(expression);
    expect(getComputedStyle(display).overflowX).toBe("auto");
    expect(getComputedStyle(display.querySelector(".katex")!).minWidth).toBe("max-content");
    expect(container.textContent).toContain("后文。");
  });

  it.each([Md, SharedMarkdown])("preserves malformed LaTeX and the rest of the message", (Renderer) => {
    const expression = String.raw`\frac{1}{`;
    const { container } = render(<Renderer>{`$$${expression}$$\n\n后文。`}</Renderer>);
    expect(container.querySelector(".katex-error")?.textContent).toBe(expression);
    expect(container.textContent).toContain("后文。");
  });
});
