import { useEffect, useRef, useState, type KeyboardEvent, type MouseEvent, type PointerEvent } from "react";
import { usePreviewValue } from "../previewViewState";

type Size = { width: number; height: number };
type Point = { x: number; y: number };
type View = Point & { zoom: number };
const center = { x: 0, y: 0 };
const maxZoom = 400;

// Positions are offsets from the canvas center. Keep a grip on the image even
// when the user drags it to an edge or makes the preview pane narrower.
function constrain(view: View, image: Size, canvas: Size): View {
  function limit(offset: number, size: number, available: number) {
    const half = (size * view.zoom) / 200;
    const bound = available / 2 + half - Math.min(32, half, available / 2);
    return Math.max(-bound, Math.min(bound, offset));
  }
  return {
    zoom: view.zoom,
    x: limit(view.x, image.width, canvas.width),
    y: limit(view.y, image.height, canvas.height),
  };
}

function zoomAt(view: View, zoom: number, pointer: Point, image: Size, canvas: Size): View {
  // Over the margins there is no image pixel to hold in place. Zoom around
  // the image center so a small or unusually narrow image stays in reach.
  const inside = Math.abs(pointer.x - view.x) <= (image.width * view.zoom) / 200
    && Math.abs(pointer.y - view.y) <= (image.height * view.zoom) / 200;
  const anchor = inside ? pointer : view;
  const ratio = zoom / view.zoom;
  return constrain({
    zoom,
    x: anchor.x + (view.x - anchor.x) * ratio,
    y: anchor.y + (view.y - anchor.y) * ratio,
  }, image, canvas);
}

function pointerOffset(element: HTMLElement, event: { clientX: number; clientY: number }) {
  const rect = element.getBoundingClientRect();
  return { x: event.clientX - rect.left - rect.width / 2, y: event.clientY - rect.top - rect.height / 2 };
}

export function useImageView(image: Size | null) {
  const ref = useRef<HTMLDivElement>(null);
  const [canvas, setCanvas] = useState<Size>({ width: 0, height: 0 });
  const [saved, setView] = usePreviewValue<View | null>("imageView", null);
  const drag = useRef<(Point & { id: number }) | null>(null);

  useEffect(() => {
    if (!ref.current || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(([entry]) => setCanvas(entry.contentRect));
    observer.observe(ref.current);
    return () => observer.disconnect();
  }, []);

  const fit = image && canvas.width && canvas.height
    ? 100 * Math.min(1, canvas.width / image.width, canvas.height / image.height)
    : 100;
  const minZoom = Math.min(10, fit);
  const view = saved && image ? constrain(saved, image, canvas) : { ...center, zoom: fit };

  useEffect(() => {
    const element = ref.current;
    if (!element || !image) return;
    const wheel = (event: WheelEvent) => {
      if (!event.deltaY || event.defaultPrevented) return;
      event.preventDefault();
      const unit = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? canvas.height : 1;
      const delta = Math.max(-160, Math.min(160, event.deltaY * unit));
      const factor = Math.exp(-delta * 0.002);
      const anchor = pointerOffset(element, event);
      setView((previous) => {
        const current = previous ? constrain(previous, image, canvas) : { ...center, zoom: fit };
        const zoom = Math.max(minZoom, Math.min(maxZoom, current.zoom * factor));
        return zoom === current.zoom ? previous : zoomAt(current, zoom, anchor, image, canvas);
      });
    };
    element.addEventListener("wheel", wheel, { passive: false });
    return () => element.removeEventListener("wheel", wheel);
  }, [canvas, fit, image, minZoom, setView]);

  function pan(dx: number, dy: number) {
    if (!image) return;
    setView((previous) => {
      if (!previous) return null;
      const current = constrain(previous, image, canvas);
      return constrain({ zoom: current.zoom, x: current.x + dx, y: current.y + dy }, image, canvas);
    });
  }
  function startDrag(event: PointerEvent<HTMLDivElement>) {
    if (!saved || event.button !== 0 || !event.isPrimary) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    drag.current = { id: event.pointerId, x: event.clientX, y: event.clientY };
  }
  function moveDrag(event: PointerEvent<HTMLDivElement>) {
    const last = drag.current;
    if (last?.id !== event.pointerId) return;
    pan(event.clientX - last.x, event.clientY - last.y);
    drag.current = { id: event.pointerId, x: event.clientX, y: event.clientY };
  }
  function zoomTo(zoom: number, anchor = center) {
    if (!image) return;
    setView(zoomAt(view, Math.max(minZoom, Math.min(maxZoom, zoom)), anchor, image, canvas));
  }
  return {
    view, minZoom, maxZoom, fitting: saved === null,
    reset: () => setView(null),
    zoomTo,
    viewport: {
      ref,
      onPointerDown: startDrag,
      onPointerMove: moveDrag,
      onLostPointerCapture: () => { drag.current = null; },
      onDoubleClick(event: MouseEvent<HTMLDivElement>) {
        if (saved) setView(null);
        else zoomTo(fit < 100 ? 100 : 200, pointerOffset(event.currentTarget, event));
      },
      onKeyDown(event: KeyboardEvent) {
        if (!saved || event.metaKey || event.ctrlKey || event.altKey) return;
        switch (event.key) {
          case "ArrowUp": pan(0, 40); break;
          case "ArrowDown": pan(0, -40); break;
          case "ArrowLeft": pan(40, 0); break;
          case "ArrowRight": pan(-40, 0); break;
          default: return;
        }
        event.preventDefault();
      },
    },
  };
}
