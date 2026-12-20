import { useEffect, useRef, useState, type RefObject } from "react";

function carriesFiles(event: DragEvent): boolean {
  return Array.from(event.dataTransfer?.types ?? []).includes("Files");
}

/** Handles browser/WebView file drops for surfaces that cannot expose native paths. */
export function useFileDropZone(
  surface: RefObject<HTMLElement | null>,
  onFiles: (files: File[]) => void,
  enabled = true,
): boolean {
  const receive = useRef(onFiles);
  receive.current = onFiles;
  const [active, setActive] = useState(false);

  useEffect(() => {
    const element = surface.current;
    if (!enabled || !element) return;
    let depth = 0;
    const reset = () => {
      depth = 0;
      setActive(false);
    };
    const onDragEnter = (event: DragEvent) => {
      if (!carriesFiles(event)) return;
      event.preventDefault();
      depth += 1;
      setActive(true);
    };
    const onDragOver = (event: DragEvent) => {
      if (!carriesFiles(event)) return;
      event.preventDefault();
      if (event.dataTransfer) event.dataTransfer.dropEffect = "copy";
      setActive(true);
    };
    const onDragLeave = (event: DragEvent) => {
      if (!carriesFiles(event)) return;
      event.preventDefault();
      depth = Math.max(0, depth - 1);
      if (depth === 0) setActive(false);
    };
    const onDrop = (event: DragEvent) => {
      if (!carriesFiles(event)) return;
      event.preventDefault();
      reset();
      const files = Array.from(event.dataTransfer?.files ?? []);
      if (files.length > 0) receive.current(files);
    };
    element.addEventListener("dragenter", onDragEnter);
    element.addEventListener("dragover", onDragOver);
    element.addEventListener("dragleave", onDragLeave);
    element.addEventListener("drop", onDrop);
    return () => {
      element.removeEventListener("dragenter", onDragEnter);
      element.removeEventListener("dragover", onDragOver);
      element.removeEventListener("dragleave", onDragLeave);
      element.removeEventListener("drop", onDrop);
      depth = 0;
    };
  }, [enabled, surface]);

  return active;
}
