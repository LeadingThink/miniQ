---
name: video-understanding
displayName: 视频理解与分析
description: Inspect local videos, phone recordings, and screen recordings by reading metadata, sampling overview and high-resolution frames, cropping or rotating fine details, and transcribing speech. Use when the user attaches a video, shares a video path, or asks about events, text, handwriting, timing, or audio in a clip.
version: 1
origin: bundled
allowed_tools: [view_video, view_image, transcribe_audio]
---

# Video Understanding

Use `view_video` to inspect local video files directly with vision, and `transcribe_audio` when spoken dialogue or narration matters.

## Inspect coarse-to-fine

1. **Metadata or overview first**:
   - If you only need duration, resolution, frame rate, or whether an audio track exists, call `view_video` with `mode: "metadata"`.
   - Otherwise, start with a low-resolution overview: call `view_video` with default `resolution: 360` and `maxFrames: 10` (omit `fps` so frames distribute evenly across the clip). For clips longer than 5 minutes, keep overview sampling at or below `0.2` fps.
2. **Zoom into relevant moments**:
   - Once you identify the key time window from the overview timestamps, call `view_video` on a narrow `[start, end]` range with higher `fps` (for example `2–4` fps for fast motion) and `original: true` (or `resolution: 720` / `1080`).
   - Follow `nextStart` whenever `selectionComplete` is `false` instead of guessing unseen segments.
3. **Read small text, handwriting, or tilted subjects**:
   - Pass normalized `crop: { x, y, width, height }` and `rotate` (clockwise degrees) with `original: true` to isolate and straighten the target region at full pixel clarity.
   - If multiple nearby frames are partially occluded (such as a hand writing on paper), sample densely across the hand-away moments and cross-check every character across those frames.
4. **Transcribe speech accurately**:
   - Check `metadata.hasAudio` first. If speech or narration is relevant and audio exists, call `transcribe_audio` (pass `start` and `end` in seconds for long videos so only the needed window is transcribed).
   - Never claim to have heard an audio track you did not transcribe, and distinguish a silent/no-audio clip from an untranscribed one.
5. **Ground conclusions in timestamps**:
   - Cite concrete timestamps (for example `00:01.600`) for key events, visual readings, or suggested cut points so the user can verify directly.
