import type { RpcClient } from "./rpc";
import type { Artifact } from "./types";

export interface InteractiveChartScope {
  client: Pick<RpcClient, "call">;
  sessionId: string;
  titles: ReadonlyMap<string, string>;
}

export function interactiveChartScope(
  client?: RpcClient,
  sessionId?: string | null,
  artifacts?: readonly Artifact[],
): InteractiveChartScope | undefined {
  if (!client || !sessionId || !artifacts) return;
  const titles = new Map(artifacts
    .filter((artifact) => artifact.sessionId === sessionId && artifact.kind === "interactive-chart")
    .map((artifact) => [artifact.id, artifact.title]));
  if (titles.size) return { client, sessionId, titles };
}

/** Use the actual source lines as well as the parsed code block. Markdown
 * parsers also emit a code block for an opener with no closing fence. */
export function closedChartArtifactId(open: string, body: string, close: string): string | undefined {
  const opener = /^[ \t]*(?:>[ \t]*)*(`{3,}|~{3,})[ \t]*miniq-chart[ \t]*$/.exec(open)?.[1];
  const closer = /^[ \t]*(?:>[ \t]*)*(`{3,}|~{3,})[ \t]*$/.exec(close)?.[1];
  if (!opener || !closer || opener[0] !== closer[0] || closer.length < opener.length) return;
  return /^[ \t]*(art_[A-Za-z0-9_-]+)[ \t]*$/.exec(body)?.[1];
}
