import { FileText } from "lucide-react";
import { createContext, isValidElement, memo, useContext, useMemo, useRef } from "react";
import { MarkdownLocalFilesContext, webMarkdownUrl } from "../markdownPolicy";
import { MarkdownImage } from "./MarkdownImage";
import { MarkdownCodeBlock } from "./MarkdownCodeBlock";
import type {
  AnchorHTMLAttributes,
  ComponentPropsWithoutRef,
  MouseEvent,
  ReactNode,
} from "react";
import "katex/dist/katex.min.css";
import rehypeKatex from "rehype-katex";
import ReactMarkdown, { type Components, type Options as MarkdownRendererOptions } from "react-markdown";
import remarkGfm from "remark-gfm";
import remarkMath from "remark-math";
import { openExternalUrl } from "../externalLinks";
import {
  isExplicitLocalFileReference,
  openLocalFile,
  resolveLocalFileReference,
  type LocalFileTarget,
} from "../localFiles";
import { normalizeMathDelimiters, normalizeMathWithSourceLines } from "../markdownMath";
import { closedChartArtifactId, type InteractiveChartScope } from "../interactiveChartArtifacts";
import { ChartArtifact } from "./ChartArtifact";
import { remarkHeadingIds } from "../markdownOutline";
import { splitMarkdownBlocks } from "../markdownBlocks";
import { markdownWithImagePreview, remarkQuotedFileLinks, type MarkdownImagePreview } from "../markdownFileLinks";
import { fileReferenceAttributes, resolveMarkdownLinkTarget } from "../markdownLinkTarget";
import { useLinkContextMenu } from "../hooks/useLinkContextMenu";
import { useSessionFileAccess } from "../sessionFileAccess";

function FileReference(props: {
  children: ReactNode;
  target: LocalFileTarget;
  onOpenFile?: (target: LocalFileTarget) => void;
}) {
  const location = props.target.line ? `:${props.target.line}` : "";

  return (
    <button
      type="button"
      className="file-reference"
      title={`${props.target.path}${location}`}
      {...fileReferenceAttributes(props.target)}
      onClick={() => props.onOpenFile?.(props.target)}
    >
      <FileText size={15} aria-hidden="true" />
      <span>{props.children}</span>
    </button>
  );
}

function nodeText(node: ReactNode): string {
  if (typeof node === "string" || typeof node === "number") return String(node);
  if (Array.isArray(node)) return node.map(nodeText).join("");
  if (isValidElement<{ children?: ReactNode }>(node))
    return nodeText(node.props.children);
  return "";
}

function MarkdownLink(
  props: AnchorHTMLAttributes<HTMLAnchorElement> & {
    node?: unknown;
    workspacePath?: string | null;
    referenceBasePath?: string | null;
    onOpenFile?: (target: LocalFileTarget) => void;
    onOpenUrl?: (url: string) => void;
  },
) {
  const {
    node: _node,
    workspacePath,
    referenceBasePath,
    onOpenFile,
    onOpenUrl,
    ...anchorProps
  } = props;
  if (props.href?.startsWith("#")) {
    return <a {...anchorProps} />;
  }
  const resolutionBase = referenceBasePath ?? workspacePath;
  const target = props.href ? resolveMarkdownLinkTarget(props.href, resolutionBase, nodeText(props.children)) : null;
  const filePath = target?.kind === "file" ? target.target : null;
  if (filePath) {
    const handleFileClick = (event: MouseEvent<HTMLAnchorElement>) => {
      props.onClick?.(event);
      if (event.defaultPrevented) return;
      event.preventDefault();
      if (onOpenFile) onOpenFile(filePath);
      else void openLocalFile(filePath.path, workspacePath);
    };
    const location = filePath.line ? `:${filePath.line}` : "";
    return (
      <a
        {...anchorProps}
        className="file-reference-link"
        title={`${filePath.path}${location}`}
        {...fileReferenceAttributes(filePath)}
        onClick={handleFileClick}
      />
    );
  }

  const url = target?.kind === "url" ? target.url : null;
  const handleClick = (event: MouseEvent<HTMLAnchorElement>) => {
    props.onClick?.(event);
    if (event.defaultPrevented) return;

    // Open recognized external URLs in the system browser
    if (url) {
      event.preventDefault();
      if (
        onOpenUrl &&
        /^https?:/i.test(url)
      ) {
        onOpenUrl(url);
      } else {
        void openExternalUrl(url).catch(() => undefined);
      }
      return;
    }

    // Prevent default navigation for any non-external URL to avoid SPA reload
    event.preventDefault();
  };

  return <a {...anchorProps} rel="noreferrer" onClick={handleClick} />;
}

function MarkdownCode(
  props: ComponentPropsWithoutRef<"code"> & {
    node?: unknown;
    workspacePath?: string | null;
    referenceBasePath?: string | null;
    onOpenFile?: (target: LocalFileTarget) => void;
  },
) {
  const {
    children,
    node: _node,
    workspacePath,
    referenceBasePath,
    onOpenFile,
    ...codeProps
  } = props;
  const text = typeof children === "string" ? children : "";
  const filePath = !text.includes("\n") && isExplicitLocalFileReference(text)
    ? resolveLocalFileReference(text, referenceBasePath ?? workspacePath)
    : null;
  if (filePath) {
    return (
      <FileReference target={filePath} onOpenFile={onOpenFile}>
        {children}
      </FileReference>
    );
  }
  return <code {...codeProps}>{children}</code>;
}

/**
 * Custom URL transform that allows local file paths (Windows drive letters,
 * Unix absolute paths, relative paths) while keeping react-markdown's default
 * sanitization for web protocols. Without this, react-markdown v10 strips
 * Windows paths like `D:/path` because it treats `D:` as an unknown protocol.
 */
function localFileUrlTransform(value: string): string {
  // Allow Windows drive paths (D:\ or D:/) and UNC paths (\\server\)
  if (/^[A-Za-z]:[\\/]/.test(value) || value.startsWith("\\\\")) {
    return value;
  }
  // Allow Unix absolute paths and relative paths (no colon = no protocol)
  if (value.startsWith("/") || value.indexOf(":") === -1) {
    return value;
  }
  // Fall back to react-markdown's default safe-protocol check
  const colon = value.indexOf(":");
  const slash = value.indexOf("/");
  if (slash !== -1 && colon > slash) return value;
  const questionMark = value.indexOf("?");
  if (questionMark !== -1 && colon > questionMark) return value;
  const numberSign = value.indexOf("#");
  if (numberSign !== -1 && colon > numberSign) return value;
  if (/^(https?|file|ircs?|mailto|tel|xmpp)$/i.test(value.slice(0, colon))) return value;
  return "";
}

const InteractiveChartContext = createContext<{
  scope: InteractiveChartScope;
  originalLines: string[];
  sourceLines: number[];
} | null>(null);

const MarkdownPre: NonNullable<Components["pre"]> = (props) => {
  const interactive = useContext(InteractiveChartContext);
  const position = props.node?.position;
  const code = props.node?.children[0];
  if (interactive && position && code?.type === "element" && code.tagName === "code"
    && Array.isArray(code.properties.className) && code.properties.className.includes("language-miniq-chart")) {
    const { scope, originalLines, sourceLines } = interactive;
    const start = sourceLines[position.start.line - 1] - 1;
    const end = sourceLines[position.end.line - 1] - 1;
    if (end === start + 2 && position.end.line === position.start.line + 2) {
      const body = hastText(code).replace(/\n$/, "");
      const id = closedChartArtifactId(originalLines[start], body, originalLines[end]);
      const title = id === undefined ? undefined : scope.titles.get(id);
      if (id && title !== undefined) {
        return <ChartArtifact key={`${scope.sessionId}:${id}`} scope={scope} artifactId={id} title={title || id} />;
      }
    }
  }
  return <MarkdownCodeBlock {...props} diagrams />;
};

export function Md(props: {
  children: string;
  workspacePath?: string | null;
  referenceBasePath?: string | null;
  headingAnchors?: boolean;
  previewAssets?: { workspacePaths: readonly string[] };
  /** Conversation images are compact and expandable; documents opt out. */
  imageThumbnails?: boolean;
  imagePreview?: MarkdownImagePreview;
  /** Text is still growing at its end; parse only the open last block. */
  streaming?: boolean;
  /** Explicitly supplied by the transcript for settled assistant replies only. */
  interactiveChart?: InteractiveChartScope;
  onOpenFile?: (target: LocalFileTarget) => void;
  onOpenUrl?: (url: string) => void;
}) {
  const allowLocalFiles = useContext(MarkdownLocalFilesContext);
  const access = useSessionFileAccess();
  const workspacePath = props.workspacePath ?? access?.workspacePath;
  const referenceBasePath = props.referenceBasePath ?? workspacePath;
  const linkMenu = useLinkContextMenu(props);
  const callbacks = useRef({
    onOpenFile: props.onOpenFile,
    onOpenUrl: props.onOpenUrl,
  });
  callbacks.current = {
    onOpenFile: props.onOpenFile,
    onOpenUrl: props.onOpenUrl,
  };
  const handlers = useMemo(
    () => ({
      openFile: (target: LocalFileTarget) =>
        callbacks.current.onOpenFile?.(target),
      openUrl: (url: string) => callbacks.current.onOpenUrl?.(url),
    }),
    [],
  );
  const hasFileHandler = Boolean(props.onOpenFile);
  const hasUrlHandler = Boolean(props.onOpenUrl);
  const roots = JSON.stringify(props.previewAssets?.workspacePaths ?? access?.workspacePaths ?? []);
  const imageThumbnails = props.imageThumbnails ?? true;
  const ImageRenderer = useMemo(() => {
    const workspacePaths: string[] = JSON.parse(roots);
    return function AssetImage({
      src,
      alt,
      title,
    }: ComponentPropsWithoutRef<"img">) {
      if (!/^https?:\/\//i.test(src ?? "") && (!allowLocalFiles || !workspacePath || !referenceBasePath)) {
        return <img alt={alt} title={title} />;
      }
      return (
        <MarkdownImage
          expandable={imageThumbnails}
          src={src}
          alt={alt}
          title={title}
          workspacePath={workspacePath ?? ""}
          workspacePaths={workspacePaths}
          referenceBasePath={referenceBasePath ?? ""}
        />
      );
    };
  }, [allowLocalFiles, roots, workspacePath, referenceBasePath, imageThumbnails]);
  // Stable event bridges still dispatch to the latest session's callbacks, so
  // the renderer configuration only changes with real rendering options.
  const options = useMemo((): MarkdownOptions => ({
    components: {
      a: (linkProps) => !allowLocalFiles && !linkProps.href ? <span>{linkProps.children}</span> : (
        <MarkdownLink
          {...linkProps}
          workspacePath={workspacePath}
          referenceBasePath={referenceBasePath}
          onOpenFile={hasFileHandler ? handlers.openFile : undefined}
          onOpenUrl={hasUrlHandler ? handlers.openUrl : undefined}
        />
      ),
      code: (codeProps) => !allowLocalFiles ? <code className={codeProps.className}>{codeProps.children}</code> : (
        <MarkdownCode
          {...codeProps}
          workspacePath={workspacePath}
          referenceBasePath={referenceBasePath}
          onOpenFile={hasFileHandler ? handlers.openFile : undefined}
        />
      ),
      table: MarkdownTable,
      pre: MarkdownPre,
      img: ImageRenderer,
    },
    remarkPlugins: props.headingAnchors ? HEADING_REMARK_PLUGINS : REMARK_PLUGINS,
    urlTransform: allowLocalFiles ? localFileUrlTransform : webMarkdownUrl,
  }), [
    workspacePath, referenceBasePath, props.headingAnchors,
    ImageRenderer, handlers, hasFileHandler, hasUrlHandler, allowLocalFiles,
  ]);
  const content = useMemo(() => markdownWithImagePreview(props.children, props.imagePreview ?? "all"),
    [props.children, props.imagePreview]);
  const scope = !props.streaming && allowLocalFiles ? props.interactiveChart : undefined;
  const interactive = useMemo(() => {
    if (!scope) return null;
    const normalized = normalizeMathWithSourceLines(content);
    return { scope, ...normalized, originalLines: content.split(/\r\n|\n|\r/) };
  }, [scope, content]);
  const source = interactive?.content ?? normalizeMathDelimiters(content);
  if (props.streaming) {
    // Streaming output grows at the end: completed blocks keep their parsed
    // subtree and only the open last block is parsed again for each frame.
    return <div className="md" onContextMenu={linkMenu.onContextMenu} onKeyDown={linkMenu.onKeyDown}>
      {splitMarkdownBlocks(source).map((block, index) => (
        <MarkdownBlock key={index} source={block} options={options} />
      ))}
      {linkMenu.menu}
    </div>;
  }
  return <div className="md" onContextMenu={linkMenu.onContextMenu} onKeyDown={linkMenu.onKeyDown}>
    <InteractiveChartContext.Provider value={interactive}>
      <MarkdownBlock source={source} options={options} />
    </InteractiveChartContext.Provider>
    {linkMenu.menu}
  </div>;
}

type PluggableList = NonNullable<MarkdownRendererOptions["remarkPlugins"]>;

interface MarkdownOptions {
  components: Components;
  remarkPlugins: PluggableList;
  urlTransform: (value: string) => string;
}

const REMARK_PLUGINS: PluggableList = [remarkGfm, remarkMath, remarkQuotedFileLinks];
const HEADING_REMARK_PLUGINS: PluggableList = [...REMARK_PLUGINS, remarkHeadingIds];
const REHYPE_PLUGINS: PluggableList = [[rehypeKatex, { strict: false, throwOnError: false }]];

/** Completed messages and completed streaming blocks keep their parsed
 * subtree while another message or the open block changes. */
const MarkdownBlock = memo(function MarkdownBlock({ source, options }: { source: string; options: MarkdownOptions }) {
  return (
    <ReactMarkdown
      urlTransform={options.urlTransform}
      components={options.components}
      rehypePlugins={REHYPE_PLUGINS}
      remarkPlugins={options.remarkPlugins}
    >
      {source}
    </ReactMarkdown>
  );
});

type HastNode = { type: string; tagName?: string; value?: string; children?: HastNode[] };

function hastText(node: HastNode | undefined): string {
  if (!node) return "";
  if (node.type === "text") return node.value ?? "";
  return (node.children ?? []).map(hastText).join("");
}

function hastRows(node: HastNode | undefined): HastNode[] {
  if (!node) return [];
  if (node.tagName === "tr") return [node];
  return (node.children ?? []).flatMap(hastRows);
}

const INDEX_HEADER = /^(#|序号|编号|序|排名|步骤|no\.?|id|idx|index|rank)$/i;
const INDEX_CELL = /^[#(（]?\d{1,4}[.)）、]?$/;

/** True when the first column holds row numbers (序号, #, 1/2/3…) so it can
 * stay on one line instead of wrapping digit by digit in narrow tables. */
export function tableHasIndexColumn(node: HastNode | undefined): boolean {
  const rows = hastRows(node);
  const firstCells = rows.map((row) =>
    hastText((row.children ?? []).find((child) => child.tagName === "th" || child.tagName === "td")).trim());
  if (firstCells.length === 0) return false;
  const [header, ...body] = firstCells;
  if (INDEX_HEADER.test(header)) return true;
  const filled = body.filter(Boolean);
  return filled.length > 0 && filled.every((cell) => INDEX_CELL.test(cell));
}

/** GFM tables scroll horizontally inside their own wrapper instead of
 * squeezing columns or widening the whole message. */
function MarkdownTable({ node, className, ...rest }: ComponentPropsWithoutRef<"table"> & { node?: unknown }) {
  const indexed = tableHasIndexColumn(node as HastNode | undefined);
  return (
    <div className="md-table-wrap" tabIndex={0}>
      <table {...rest} className={[className, indexed ? "md-table-indexed" : ""].filter(Boolean).join(" ") || undefined} />
    </div>
  );
}
