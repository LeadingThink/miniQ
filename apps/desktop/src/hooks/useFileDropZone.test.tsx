// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { useRef } from "react";
import { useFileDropZone } from "./useFileDropZone";

afterEach(cleanup);

function DropSurface(props: { onFiles: (files: File[]) => void }) {
  const surface = useRef<HTMLDivElement>(null);
  const active = useFileDropZone(surface, props.onFiles);
  return <div ref={surface} aria-label="文件拖放区域" data-active={active ? "true" : "false"} />;
}

it("accepts files dropped anywhere on the surface and exposes drag state", () => {
  const onFiles = vi.fn();
  render(<DropSurface onFiles={onFiles} />);
  const surface = screen.getByLabelText("文件拖放区域");
  const file = new File(["content"], "report.pdf", { type: "application/pdf" });
  fireEvent.dragEnter(surface, { dataTransfer: { types: ["Files"] } });
  expect(surface.getAttribute("data-active")).toBe("true");
  fireEvent.drop(surface, { dataTransfer: { types: ["Files"], files: [file] } });
  expect(onFiles).toHaveBeenCalledExactlyOnceWith([file]);
  expect(surface.getAttribute("data-active")).toBe("false");
});

it("does not claim text drags", () => {
  const onFiles = vi.fn();
  render(<DropSurface onFiles={onFiles} />);
  const surface = screen.getByLabelText("文件拖放区域");
  const event = new Event("dragover", { bubbles: true, cancelable: true });
  Object.defineProperty(event, "dataTransfer", { value: { types: ["text/plain"] } });
  act(() => surface.dispatchEvent(event));
  expect(event.defaultPrevented).toBe(false);
  expect(surface.getAttribute("data-active")).toBe("false");
});
