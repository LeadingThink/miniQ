---
name: video-understanding
displayName: 视频理解与分析
description: Inspect local videos, phone recordings, and screen recordings by reading metadata, sampling interleaved timestamped frames, cropping or rotating fine details, and listening to native 24 kHz audio or transcribing speech. Use when the user attaches a video, shares a video path, or asks about events, text, handwriting, timing, or sound in a clip.
version: 1
origin: bundled
allowed_tools: [view_video, view_image, transcribe_audio]
---

# Video Understanding

Use `view_video` to inspect local video files directly with interleaved frame timestamps and native 24 kHz WAV audio.

## Inspect coarse-to-fine

1. **Metadata or overview first**:
   - If you only need duration, resolution, frame rate, or whether an audio track exists, call `view_video` with `modalities: []`.
   - Otherwise, start with a low-resolution overview: call `view_video` with `modalities: ["frames"]`, default `resolution: 360`, and `maxFrames: 10` (omit `fps` so frames distribute evenly across the clip). For clips longer than 5 minutes, keep overview sampling at or below `0.2` fps.
2. **Zoom into relevant moments**:
   - Once you identify the key time window from the interleaved `Frame at X.XXX seconds` labels, call `view_video` on a narrow `[start, end]` range with higher `fps` (for example `2–4` fps for fast motion) and `original: true` (or `resolution: 720` / `1080`).
   - Follow `nextStart` (or `audioNextStart`) whenever `selectionComplete` is `false` instead of guessing unseen segments.
3. **Read small text, handwriting, or tilted subjects**:
   - Pass normalized `crop: { x, y, width, height }` and `rotate` (clockwise degrees) with `original: true` to isolate and straighten the target region at full pixel clarity.
   - If multiple nearby frames are partially occluded (such as a hand writing on paper), sample densely across the hand-away moments and cross-check every character across those frames.
4. **Inspect audio directly (or transcribe when needed)**:
   - Check `metadata.hasAudio` first. When speech, tone, music, or ambient sound matters and the active model accepts native audio input (such as Gemini or OpenAI audio-capable models), call `view_video` with `modalities: ["audio"]` or `modalities: ["frames", "audio"]` to listen directly to the 24 kHz WAV clip.
   - If the active protocol reports that `input_audio` was omitted (for example Anthropic Messages API) or you need a full text transcript of long speech, call `transcribe_audio` (pass `start` and `end` in seconds to target the relevant clip).
   - Never claim to have heard an audio track you did not inspect, and distinguish `no_audio_track` from an uninspected soundtrack.
5. **Ground conclusions in timestamps**:
   - Cite concrete timestamps (for example `00:01.600`) for key visual events, audio cues, or suggested cut points so the user can verify directly.
