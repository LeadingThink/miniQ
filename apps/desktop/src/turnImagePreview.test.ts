import { expect, it } from "vitest";
import { selectTurnImagePreview } from "./turnImagePreview";
import { createTimelineItemsWithArtifacts, groupTimeline } from "./timelineModel";
import { groupTimelineTurns } from "./timelineTurns";
import type { Artifact, Message } from "./types";

const user: Message = { id: "u", sessionId: "s", role: "user", content: "画图", createdAt: "2026-12-15T00:00:00Z" };
const reply: Message = { id: "a", sessionId: "s", role: "assistant", assistantKind: "final", content: "已完成", createdAt: "2026-12-15T00:00:03Z" };
const first: Artifact = { id: "first", sessionId: "s", path: "/work/first.png", title: "第一张", kind: "image", createdAt: "2026-12-15T00:00:01Z" };
const last: Artifact = { ...first, id: "last", path: "/work/last.png", createdAt: "2026-12-15T00:00:02Z" };
const turn = (messages: Message[], artifacts: Artifact[]) => groupTimelineTurns(groupTimeline(createTimelineItemsWithArtifacts(messages, [], artifacts)))[0];

it("chooses the newest artifact regardless of input array order", () => {
  expect(selectTurnImagePreview(turn([user, reply], [last, first]), "/work")).toEqual({ kind: "artifact", key: "artifact:last" });
});

it("prioritizes the final reply's embedded image over recorded drafts", () => {
  expect(selectTurnImagePreview(turn([user, { ...reply, content: "![最终图](/work/final.png)" }], [first, last]), "/work"))
    .toEqual({ kind: "markdown", key: "message:a" });
});

it("matches relative final references to their recorded artifact", () => {
  expect(selectTurnImagePreview(turn([user, { ...reply, content: "[下载最终图](first.png)" }], [first, last]), "/work"))
    .toEqual({ kind: "artifact", key: "artifact:first" });
});

it("chooses the last linked image when the final file is not recorded", () => {
  expect(selectTurnImagePreview(turn([user, { ...reply, content: "[草图](draft.png)\n[成品](final.png)" }], [first]), "/work"))
    .toEqual({ kind: "file", key: "message:a", path: "/work/final.png" });
});

it("does not treat interim or tool images as final previews", () => {
  const content = "![中间图片](/work/draft.png)";
  expect(selectTurnImagePreview(turn([user, { ...reply, id: "interim", assistantKind: "interim", content },
    { ...reply, id: "tool", role: "tool", content }, reply], [first]), "/work"))
    .toEqual({ kind: "artifact", key: "artifact:first" });
});

it("leaves non-image turns without an image selection", () => {
  expect(selectTurnImagePreview(turn([user, { ...reply, content: "[视频](clip.mp4)" }], [{ ...first, path: "/work/clip.mp4", kind: "video" }]), "/work")).toBeNull();
});

it("uses the latest artifacts when the newest final reply has no image reference", () => {
  const earlier = { ...reply, id: "earlier", content: "![旧回复](/work/old.png)", createdAt: "2026-12-15T00:00:01.500Z" };
  expect(selectTurnImagePreview(turn([user, earlier, reply], [first, last]), "/work"))
    .toEqual({ kind: "artifact", key: "artifact:last" });
});
