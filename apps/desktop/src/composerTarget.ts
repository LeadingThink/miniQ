import type { RefObject } from "react";

export type ComposerPoint = { x: number; y: number };
export type ComposerTarget = {
  input: RefObject<HTMLElement | null>;
  /** The complete drop surface, which can include attachment chips above the input. */
  dropTarget?: RefObject<HTMLElement | null>;
};

function usable(input: HTMLElement | null): input is HTMLElement {
  return !!input && input.isConnected && !input.closest("[hidden], [inert], [aria-hidden='true']");
}

function containsPoint(element: HTMLElement, point: ComposerPoint): boolean {
  const rect = element.getBoundingClientRect();
  if (rect.width <= 0 || rect.height <= 0) return false;
  const scale = typeof window === "undefined" ? 1 : window.devicePixelRatio || 1;
  return [
    point,
    { x: point.x / scale, y: point.y / scale },
    { x: point.x * scale, y: point.y * scale },
  ].some(({ x, y }) =>
    x >= rect.left && x <= rect.right && y >= rect.top && y <= rect.bottom,
  );
}

/**
 * Chooses a visible composer, preferring the native drop position when one is
 * available. Tauri reports physical coordinates on some platforms and logical
 * coordinates on others, so both forms are accepted before the focus fallback.
 */
export function pickComposerTarget<T extends ComposerTarget>(
  targets: readonly T[],
  point?: ComposerPoint,
): T | undefined {
  const candidates = targets.filter((target) => usable(target.input.current));
  if (point) {
    const positioned = candidates.filter((target) =>
      target.dropTarget?.current && containsPoint(target.dropTarget.current, point),
    );
    if (positioned.length > 0) return positioned[positioned.length - 1];
  }
  return candidates.find((target) => target.input.current === document.activeElement)
    ?? candidates[candidates.length - 1];
}
