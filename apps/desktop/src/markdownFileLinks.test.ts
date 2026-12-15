import { expect, it } from "vitest";
import { markdownFileLinks, markdownImages, markdownWithImagePreview } from "./markdownFileLinks";

it("uses Markdown syntax for balanced paths and reference links", () => {
  expect(markdownFileLinks('`[方案](/w/计划(新版).pdf)`\n\n[附件][report]\n\n[report]: /w/report.docx')).toEqual([
    "/w/计划(新版).pdf",
    "/w/report.docx",
  ]);
});

it("does not collect fenced examples, commands, images or unsafe schemes", () => {
  expect(markdownFileLinks([
    '~~~md\n`[示例](/w/a.pdf)`\n~~~',
    '```md\n[示例](/w/b.pdf)\n```',
    '`echo [示例](/w/c.pdf)`',
    '`[外链](https://example.com/a.pdf)`',
    '`[危险](javascript:alert(1))`',
    '![附图](/w/d.png)',
  ].join('\n\n'))).toEqual([]);
});

it("keeps Windows paths and source line suffixes", () => {
  expect(markdownFileLinks('`[数据](D:/work/data.xlsx)`\n`[代码](/w/a.ts:42)`')).toEqual([
    "D:/work/data.xlsx", "/w/a.ts:42",
  ]);
});

it("keeps the last actual image while preserving earlier references, code and all text", () => {
  const content = "![过程图](/w/draft.png)\n\n`![代码](/w/code.png)`\n\n```md\n![示例](/w/example.png)\n```\n\n![最终图][result]\n\n[result]: /w/final.png\n\n完整的后文。";
  expect(markdownImages(content).map((image) => image.url)).toEqual(["/w/draft.png", "/w/final.png"]);
  expect(markdownWithImagePreview(content, "last")).toBe(content.replace("![过程图]", "[过程图]"));
  expect(markdownWithImagePreview(content, "none")).toBe(content.replace("![过程图]", "[过程图]").replace("![最终图]", "[最终图]"));
  expect(markdownWithImagePreview(content, "all")).toBe(content);
});

it("selects an occurrence even when the same image URL is repeated", () => {
  const content = "![第一张](/w/same.png)\n\n![最后一张](/w/same.png)";
  expect(markdownWithImagePreview(content, "last")).toBe("[第一张](/w/same.png)\n\n![最后一张](/w/same.png)");
});

it("does not discard long image lists or their file paths", () => {
  const content = Array.from({ length: 30 }, (_, index) => `![图片 ${index}](/w/${index}.png)`).join("\n\n");
  const output = markdownWithImagePreview(content, "last");
  expect(markdownImages(output).map((image) => image.url)).toEqual(["/w/29.png"]);
  expect(markdownFileLinks(output)).toHaveLength(29);
  expect(output.replaceAll("![", "[")).toBe(content.replaceAll("![", "["));
});
