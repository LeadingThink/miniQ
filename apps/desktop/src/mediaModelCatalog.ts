export type MediaModelKind = "image" | "video" | "speech" | "music";

export interface MediaModelPreferences {
  image: string;
  video: string;
  speech: string;
  music: string;
}

export interface MediaCapabilityModel {
  id: string;
  kind: string;
}

export interface MediaCapabilitiesResult {
  configured: boolean;
  freshness: "fresh" | "stale" | "missing" | "unconfigured";
  snapshot: { models: MediaCapabilityModel[] } | null;
  lastError: string | null;
}

export const MEDIA_MODEL_CATEGORIES: ReadonlyArray<{
  kind: MediaModelKind;
  label: string;
  capabilityKind: string;
}> = [
  { kind: "image", label: "图片", capabilityKind: "image" },
  { kind: "video", label: "视频", capabilityKind: "video" },
  { kind: "speech", label: "语音", capabilityKind: "tts" },
  { kind: "music", label: "音乐", capabilityKind: "music" },
];

export function mediaModelsForKind(
  result: MediaCapabilitiesResult | null,
  kind: MediaModelKind,
  query = "",
): string[] {
  const capabilityKind = MEDIA_MODEL_CATEGORIES.find((category) => category.kind === kind)?.capabilityKind;
  const normalizedQuery = query.trim().toLowerCase();
  return [...new Set((result?.snapshot?.models ?? [])
    .filter((model) => model.kind === capabilityKind)
    .map((model) => model.id)
    .filter((id) => !normalizedQuery || id.toLowerCase().includes(normalizedQuery)))]
    .sort((left, right) => left.localeCompare(right));
}