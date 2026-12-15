import type { Link, Root } from "mdast";
import remarkParse from "remark-parse";
import { unified } from "unified";
import { visit } from "unist-util-visit";
import { looksLikeFileReference } from "./localFiles";

const parser = unified().use(remarkParse);

function markdownDefinitions(tree: Root): Map<string, string> {
  const definitions = new Map<string, string>();
  visit(tree, "definition", (node) => {
    if (!definitions.has(node.identifier)) definitions.set(node.identifier, node.url);
  });
  return definitions;
}

/** Image occurrences in source order, including resolved reference images. */
export function markdownImages(content: string): { url: string; offset: number }[] {
  if (!content.includes("![")) return [];
  const tree = parser.parse(content);
  const definitions = markdownDefinitions(tree);
  const images: { url: string; offset: number }[] = [];
  visit(tree, ["image", "imageReference"], (node) => {
    const url = node.type === "image" ? node.url : node.type === "imageReference"
      ? definitions.get(node.identifier) : undefined;
    const offset = node.position?.start.offset;
    if (url && offset !== undefined) images.push({ url, offset });
  });
  return images;
}

export type MarkdownImagePreview = "all" | "last" | "none";

/** Earlier pictures remain clickable file references without loading previews. */
export function markdownWithImagePreview(content: string, preview: MarkdownImagePreview): string {
  if (preview === "all") return content;
  const images = markdownImages(content);
  const parts: string[] = [];
  let cursor = 0;
  images.forEach((image, index) => {
    if (preview === "last" && index === images.length - 1) return;
    parts.push(content.slice(cursor, image.offset));
    cursor = image.offset + 1; // Remove only the image marker, preserving its link and label.
  });
  parts.push(content.slice(cursor));
  return parts.join("");
}

/** Accept only a complete local link, not a command containing link syntax. */
function quotedFileLink(value: string): Link | null {
  if (!value.trim().startsWith("[")) return null;
  const tree = parser.parse(value.trim());
  const paragraph = tree.children[0];
  if (tree.children.length !== 1 || paragraph?.type !== "paragraph") return null;
  const link = paragraph.children[0];
  if (paragraph.children.length !== 1 || link?.type !== "link") return null;
  return looksLikeFileReference(link.url) ? link : null;
}

/** Models sometimes quote the whole file link rather than just its label. */
export function remarkQuotedFileLinks() {
  return (tree: Root) => {
    visit(tree, "inlineCode", (node, index, parent) => {
      if (!parent || index === undefined) return;
      const link = quotedFileLink(node.value);
      if (link) parent.children[index] = { ...link, position: node.position };
    });
  };
}

/** Use Markdown syntax for both the renderer and file cards; skip code blocks. */
export function markdownFileLinks(content: string): string[] {
  const tree = parser.parse(content);
  remarkQuotedFileLinks()(tree);
  const paths: string[] = [];
  const definitions = markdownDefinitions(tree);
  visit(tree, ["link", "linkReference"], (node) => {
    const url = node.type === "link" ? node.url : node.type === "linkReference"
      ? definitions.get(node.identifier) : undefined;
    if (url && looksLikeFileReference(url)) paths.push(url);
  });
  return paths;
}
