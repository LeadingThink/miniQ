import { describe, expect, it } from "vitest";
import { mediaModelsForKind, type MediaCapabilitiesResult } from "./mediaModelCatalog";

const capabilities: MediaCapabilitiesResult = {
  configured: true,
  freshness: "fresh",
  lastError: null,
  snapshot: {
    models: [
      { id: "image-b", kind: "image" },
      { id: "image-a", kind: "image" },
      { id: "image-a", kind: "image" },
      { id: "video-a", kind: "video" },
      { id: "speech-a", kind: "tts" },
      { id: "transcribe-a", kind: "transcription" },
      { id: "music-a", kind: "music" },
    ],
  },
};

describe("mediaModelsForKind", () => {
  it("maps the four UI categories and keeps speech separate from transcription", () => {
    expect(mediaModelsForKind(capabilities, "image")).toEqual(["image-a", "image-b"]);
    expect(mediaModelsForKind(capabilities, "video")).toEqual(["video-a"]);
    expect(mediaModelsForKind(capabilities, "speech")).toEqual(["speech-a"]);
    expect(mediaModelsForKind(capabilities, "music")).toEqual(["music-a"]);
  });

  it("uses one image category for image generation and editing models", () => {
    expect(mediaModelsForKind(capabilities, "image", "IMAGE-B")).toEqual(["image-b"]);
  });
});