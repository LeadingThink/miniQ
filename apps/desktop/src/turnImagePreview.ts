import { fileTypeInfo } from "./fileTypes";
import { resolveWorkspacePath } from "./localFiles";
import { markdownFileLinks, markdownImages } from "./markdownFileLinks";
import { timelineGroupKey } from "./timelineTiming";
import { completedTurnContent, type TimelineTurn } from "./timelineTurns";

export type TurnImagePreview =
  | { kind: "markdown" | "artifact"; key: string }
  | { kind: "file"; key: string; path: string };

/** Final replies choose the picture; tool artifacts supply the preview otherwise. */
export function selectTurnImagePreview(
  turn: TimelineTurn,
  workspacePath?: string | null,
): TurnImagePreview | null {
  const { output } = completedTurnContent(turn);
  const latestFirst = [...output].reverse();
  for (const group of latestFirst) {
    if (group.kind !== "message" || group.message.role !== "assistant"
      || group.message.assistantKind === "interim") continue;
    const key = timelineGroupKey(group);
    if (markdownImages(group.message.content).length) return { kind: "markdown", key };
    const images = markdownFileLinks(group.message.content)
      .filter((path) => fileTypeInfo(path).type === "image");
    const reference = images.at(-1);
    if (!reference) break;
    const path = resolveWorkspacePath(reference, workspacePath);
    if (!path) break;
    const artifact = latestFirst.find((candidate) => candidate.kind === "artifact"
      && resolveWorkspacePath(candidate.artifact.path, workspacePath) === path);
    return artifact ? { kind: "artifact", key: timelineGroupKey(artifact) } : { kind: "file", key, path };
  }
  const artifact = latestFirst.find((group) => group.kind === "artifact"
    && fileTypeInfo(group.artifact.path, group.artifact.kind).type === "image");
  return artifact ? { kind: "artifact", key: timelineGroupKey(artifact) } : null;
}
