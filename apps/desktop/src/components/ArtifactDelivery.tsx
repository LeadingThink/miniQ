import type { ComponentProps } from "react";
import { fileTypeInfo } from "../fileTypes";
import { resolveWorkspacePath } from "../localFiles";
import { MarkdownImage } from "./MarkdownImage";
import { ArtifactCard } from "./TimelineInteractions";

/** Video playback belongs to the single, user-opened file preview panel. */
export function ArtifactDelivery({ imagePreview = true, ...props }: ComponentProps<typeof ArtifactCard> & { imagePreview?: boolean }) {
  const { artifact, workspacePath, workspacePaths } = props;
  const path = resolveWorkspacePath(artifact.path, workspacePath);
  const type = fileTypeInfo(artifact.path, artifact.kind).type;

  return (
    <>
      {imagePreview && type === "image" && path && (
        <MarkdownImage
          expandable
          src={path}
          alt={artifact.title}
          workspacePath={workspacePath ?? ""}
          workspacePaths={workspacePaths ?? []}
          referenceBasePath={workspacePath ?? ""}
        />
      )}
      <ArtifactCard {...props} />
    </>
  );
}
