//! Bounded local video inspection via ffprobe/ffmpeg.
//!
//! Returns structured video metadata, private PNG frame observations with
//! exact timestamps (interleaved per-frame on the wire), and optional 24 kHz
//! mono PCM WAV audio clips sent directly to audio-capable models.

use std::path::Path;
use std::time::Duration;

use async_trait::async_trait;
use miniq_models::{ChatAudio, ChatImage, ImageDetail};
use miniq_protocol::RiskLevel;
use miniq_sandbox::Risk;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::process::Command;

use crate::file::path_risk;
use crate::observation;
use crate::router::{parse_input, Tool, ToolContext, ToolError};
use crate::visual::failed;

const DEFAULT_MAX_FRAMES: usize = 10;
const MAX_FRAMES_LIMIT: usize = 16;
const DEFAULT_RESOLUTION: u32 = 360;
const MIN_RESOLUTION: u32 = 64;
const MAX_RESOLUTION: u32 = 4096;
const MAX_FPS: f64 = 30.0;
const HIGH_DETAIL_RESOLUTION: u32 = 720;
const AUDIO_SAMPLE_RATE_HZ: u32 = 24_000;
const MAX_AUDIO_WINDOW_SECONDS: f64 = 120.0;
const COMMAND_TIMEOUT: Duration = Duration::from_secs(60);

#[cfg(test)]
#[path = "video_visual_tests.rs"]
mod tests;

pub struct ViewVideoTool;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum VideoModality {
    Frames,
    Audio,
}

#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct VideoCrop {
    /// Normalized left edge in [0, 1).
    #[schemars(range(min = 0.0, max = 1.0))]
    x: f64,
    /// Normalized top edge in [0, 1).
    #[schemars(range(min = 0.0, max = 1.0))]
    y: f64,
    /// Normalized width in (0, 1].
    #[schemars(range(min = 0.0, max = 1.0))]
    width: f64,
    /// Normalized height in (0, 1].
    #[schemars(range(min = 0.0, max = 1.0))]
    height: f64,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct VideoVisualInput {
    /// Local video file path (e.g. MP4, MOV, WebM, MKV, AVI, M4V).
    path: String,
    /// Modalities to extract: ["frames"] (default), ["audio"], ["frames", "audio"], or [] for metadata only.
    #[serde(default = "default_modalities")]
    modalities: Vec<VideoModality>,
    /// Inclusive window start in seconds (default 0).
    #[serde(default)]
    #[schemars(range(min = 0.0))]
    start: Option<f64>,
    /// Exclusive window end in seconds (defaults to video duration).
    #[serde(default)]
    #[schemars(range(min = 0.0))]
    end: Option<f64>,
    /// Sampling rate in frames per second (up to 30). Omit for evenly spaced overview frames.
    #[serde(default)]
    #[schemars(range(min = 0.0, max = 30.0))]
    fps: Option<f64>,
    /// Maximum short-side pixels when downscaling (64-4096, default 360). Ignored when original=true.
    #[serde(default)]
    #[schemars(range(min = 64, max = 4096))]
    resolution: Option<u32>,
    /// Extract native unscaled frame pixels with high detail (ideal for small or handwritten text).
    #[serde(default)]
    original: bool,
    /// Maximum frames returned in one call (1-16, default 10). Follow nextStart to inspect remaining frames.
    #[serde(default = "default_max_frames")]
    #[schemars(range(min = 1, max = 16))]
    max_frames: usize,
    /// Optional normalized crop region applied after display rotation and before scaling.
    #[serde(default)]
    crop: Option<VideoCrop>,
    /// Optional clockwise rotation in degrees (-180 to 180) applied after crop.
    #[serde(default)]
    #[schemars(range(min = -180.0, max = 180.0))]
    rotate: Option<f64>,
}

fn default_modalities() -> Vec<VideoModality> {
    vec![VideoModality::Frames]
}

fn default_max_frames() -> usize {
    DEFAULT_MAX_FRAMES
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VideoMetadata {
    pub(crate) duration_seconds: f64,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) source_fps: Option<f64>,
    pub(crate) has_audio: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct FramePlan {
    window_start: f64,
    window_end: f64,
    timestamps: Vec<f64>,
    next_start: Option<f64>,
    selection_complete: bool,
}

#[async_trait]
impl Tool for ViewVideoTool {
    fn name(&self) -> &str {
        "view_video"
    }

    fn description(&self) -> &str {
        "Inspect a local video's metadata, timestamped frames, and native 24 kHz WAV audio directly with the model. Automatically provisions managed ffprobe/ffmpeg if not on PATH. Pass modalities=[] for metadata only, ['frames'] (default) for visual frames with per-frame timestamps, ['audio'] or ['frames','audio'] to send raw audio directly to audio-capable models (up to 120s per call; follow audioNextStart for longer clips). Default overview extracts up to 10 frames at 360px short side; narrow start/end with higher fps, original=true, crop, or rotate to read fine details or handwriting."
    }

    fn parameters_schema(&self) -> Value {
        serde_json::to_value(schemars::schema_for!(VideoVisualInput)).expect("video visual schema")
    }

    fn evaluate_risk(&self, ctx: &ToolContext, input: &Value) -> Risk {
        path_risk(
            ctx,
            input,
            RiskLevel::Low,
            "read-only video visual and audio inspection",
        )
    }

    async fn execute(&self, ctx: &ToolContext, raw: Value) -> Result<Value, ToolError> {
        let input: VideoVisualInput = parse_input(raw)?;
        validate_input(&input)?;
        let path = ctx
            .resolve_read_path(&input.path)
            .map_err(|error| ToolError::SandboxDenied(error.to_string()))?;
        if !path.is_file() {
            return Err(ToolError::InvalidInput(
                "video path must be a regular file".into(),
            ));
        }

        let binaries = crate::media_binaries::ensure_ffmpeg_ready(ctx).await?;
        let metadata = probe_metadata(ctx, &binaries.ffprobe, &path).await?;
        let want_frames = input.modalities.contains(&VideoModality::Frames);
        let want_audio = input.modalities.contains(&VideoModality::Audio);

        if !want_frames && !want_audio {
            return Ok(json!({
                "path": input.path,
                "kind": "video_metadata",
                "metadata": metadata,
            }));
        }

        let (window_start, window_end) = resolve_window(&input, &metadata)?;
        let mut frames = Vec::new();
        let mut next_start = None;
        let mut selection_complete = true;
        let mut high_detail = false;

        if want_frames {
            let plan = plan_frames(&input, &metadata)?;
            let resolution = if input.original {
                None
            } else {
                Some(input.resolution.unwrap_or(DEFAULT_RESOLUTION))
            };
            high_detail =
                input.original || resolution.is_some_and(|value| value >= HIGH_DETAIL_RESOLUTION);
            let filter = build_video_filter(input.crop, input.rotate, resolution);

            frames.reserve(plan.timestamps.len());
            for (index, timestamp) in plan.timestamps.iter().copied().enumerate() {
                let seek = seek_timestamp(timestamp, metadata.duration_seconds);
                let png = extract_frame_png(ctx, &binaries.ffmpeg, &path, seek, filter.as_deref())
                    .await?;
                let screenshot = observation::save(ctx, &png).map_err(failed)?;
                frames.push(json!({
                    "index": index,
                    "timestampSeconds": round_ms(timestamp),
                    "label": format_timestamp(timestamp),
                    "screenshot": screenshot,
                }));
            }
            next_start = plan.next_start.map(round_ms);
            selection_complete = plan.selection_complete;
        }

        let (audio_status, audio, audio_next_start) = if !want_audio {
            ("not_requested", Value::Null, None)
        } else if !metadata.has_audio {
            ("no_audio_track", Value::Null, None)
        } else {
            let audio_end = (window_start + MAX_AUDIO_WINDOW_SECONDS).min(window_end);
            let wav =
                extract_audio_wav(ctx, &binaries.ffmpeg, &path, window_start, audio_end).await?;
            let mut saved = observation::save_audio(ctx, &wav).map_err(failed)?;
            let samples = wav.len().saturating_sub(44) / 2;
            let label = format!(
                "Audio samples [0, {samples}) at {AUDIO_SAMPLE_RATE_HZ} Hz (window {:.3}s..{:.3}s).",
                round_ms(window_start),
                round_ms(audio_end)
            );
            saved["sampleRateHz"] = json!(AUDIO_SAMPLE_RATE_HZ);
            saved["samples"] = json!(samples);
            saved["windowSeconds"] = json!([round_ms(window_start), round_ms(audio_end)]);
            saved["label"] = json!(label);
            let next = (audio_end + 1e-3 < window_end).then(|| round_ms(audio_end));
            if next.is_some() {
                selection_complete = false;
            }
            ("present", saved, next)
        };

        Ok(json!({
            "path": input.path,
            "kind": "video_visual",
            "detail": if high_detail { "original" } else { "high" },
            "metadata": metadata,
            "windowSeconds": [round_ms(window_start), round_ms(window_end)],
            "frameCount": frames.len(),
            "frames": frames,
            "audioStatus": audio_status,
            "audio": audio,
            "nextStart": next_start,
            "audioNextStart": audio_next_start,
            "selectionComplete": selection_complete,
        }))
    }

    fn output_images(&self, ctx: &ToolContext, output: &Value) -> Vec<ChatImage> {
        let detail = if output["detail"] == "original" {
            ImageDetail::High
        } else {
            ImageDetail::Preview
        };
        output["frames"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|frame| observation::images(ctx, frame))
            .map(|mut image| {
                image.detail = detail;
                image
            })
            .collect()
    }

    fn output_audios(&self, ctx: &ToolContext, output: &Value) -> Vec<ChatAudio> {
        observation::audios(ctx, output)
    }
}

fn validate_input(input: &VideoVisualInput) -> Result<(), ToolError> {
    if !(1..=MAX_FRAMES_LIMIT).contains(&input.max_frames) {
        return Err(ToolError::InvalidInput(format!(
            "maxFrames must be between 1 and {MAX_FRAMES_LIMIT}"
        )));
    }
    if let Some(start) = input.start {
        if !start.is_finite() || start < 0.0 {
            return Err(ToolError::InvalidInput(
                "start must be a finite number >= 0".into(),
            ));
        }
    }
    if let Some(end) = input.end {
        if !end.is_finite() || end <= 0.0 {
            return Err(ToolError::InvalidInput(
                "end must be a finite number > 0".into(),
            ));
        }
        if let Some(start) = input.start {
            if end <= start {
                return Err(ToolError::InvalidInput(
                    "end must be greater than start".into(),
                ));
            }
        }
    }
    if let Some(fps) = input.fps {
        if !fps.is_finite() || fps <= 0.0 || fps > MAX_FPS {
            return Err(ToolError::InvalidInput(format!(
                "fps must be > 0 and <= {MAX_FPS}"
            )));
        }
    }
    if let Some(resolution) = input.resolution {
        if !(MIN_RESOLUTION..=MAX_RESOLUTION).contains(&resolution) {
            return Err(ToolError::InvalidInput(format!(
                "resolution must be between {MIN_RESOLUTION} and {MAX_RESOLUTION}"
            )));
        }
    }
    if let Some(crop) = input.crop {
        let valid = crop.x.is_finite()
            && crop.y.is_finite()
            && crop.width.is_finite()
            && crop.height.is_finite()
            && crop.x >= 0.0
            && crop.y >= 0.0
            && crop.width > 0.0
            && crop.height > 0.0
            && crop.x + crop.width <= 1.0 + 1e-6
            && crop.y + crop.height <= 1.0 + 1e-6;
        if !valid {
            return Err(ToolError::InvalidInput(
                "crop must use normalized values within [0, 1] with positive width/height".into(),
            ));
        }
    }
    if let Some(rotate) = input.rotate {
        if !rotate.is_finite() || !(-180.0..=180.0).contains(&rotate) {
            return Err(ToolError::InvalidInput(
                "rotate must be a finite angle between -180 and 180".into(),
            ));
        }
    }
    Ok(())
}

fn resolve_window(
    input: &VideoVisualInput,
    metadata: &VideoMetadata,
) -> Result<(f64, f64), ToolError> {
    let duration = metadata.duration_seconds;
    let window_start = input.start.unwrap_or(0.0);
    if window_start >= duration {
        return Err(ToolError::InvalidInput(format!(
            "start ({window_start}s) must be less than video duration ({duration:.3}s)"
        )));
    }
    let window_end = input.end.unwrap_or(duration).min(duration);
    if window_end <= window_start {
        return Err(ToolError::InvalidInput(
            "end must be greater than start".into(),
        ));
    }
    Ok((window_start, window_end))
}

fn plan_frames(input: &VideoVisualInput, metadata: &VideoMetadata) -> Result<FramePlan, ToolError> {
    let (window_start, window_end) = resolve_window(input, metadata)?;
    let span = window_end - window_start;

    if let Some(fps) = input.fps {
        let step = 1.0 / fps;
        let mut timestamps = Vec::with_capacity(input.max_frames);
        let mut index = 0usize;
        loop {
            let candidate = window_start + (index as f64) * step;
            if index > 0 && candidate >= window_end - 1e-6 {
                break;
            }
            if timestamps.len() == input.max_frames {
                return Ok(FramePlan {
                    window_start,
                    window_end,
                    timestamps,
                    next_start: Some(candidate),
                    selection_complete: false,
                });
            }
            timestamps.push(candidate);
            index += 1;
        }
        return Ok(FramePlan {
            window_start,
            window_end,
            timestamps,
            next_start: None,
            selection_complete: true,
        });
    }

    let max_source_frames = metadata
        .source_fps
        .map(|fps| (span * fps).ceil().max(1.0) as usize)
        .unwrap_or(input.max_frames);
    let count = input.max_frames.min(max_source_frames).max(1);
    let step = span / count as f64;
    let timestamps = (0..count)
        .map(|index| window_start + (index as f64) * step)
        .collect();
    Ok(FramePlan {
        window_start,
        window_end,
        timestamps,
        next_start: None,
        selection_complete: true,
    })
}

fn seek_timestamp(timestamp: f64, duration: f64) -> f64 {
    let safe_max = (duration - 0.05).max(0.0);
    timestamp.clamp(0.0, safe_max)
}

fn round_ms(seconds: f64) -> f64 {
    (seconds * 1000.0).round() / 1000.0
}

fn format_timestamp(seconds: f64) -> String {
    let total_ms = (seconds.max(0.0) * 1000.0).round() as u64;
    let hours = total_ms / 3_600_000;
    let minutes = (total_ms % 3_600_000) / 60_000;
    let secs = (total_ms % 60_000) / 1000;
    let millis = total_ms % 1000;
    if hours > 0 {
        format!("{hours:02}:{minutes:02}:{secs:02}.{millis:03}")
    } else {
        format!("{minutes:02}:{secs:02}.{millis:03}")
    }
}

fn build_video_filter(
    crop: Option<VideoCrop>,
    rotate: Option<f64>,
    resolution: Option<u32>,
) -> Option<String> {
    let mut filters = Vec::new();
    if let Some(crop) = crop {
        let w = crop.width.min(1.0 - crop.x).max(1e-4);
        let h = crop.height.min(1.0 - crop.y).max(1e-4);
        filters.push(format!(
            "crop=max(1\\,trunc(iw*{w:.6})):max(1\\,trunc(ih*{h:.6})):trunc(iw*{:.6}):trunc(ih*{:.6})",
            crop.x, crop.y
        ));
    }
    if let Some(degrees) = rotate.filter(|value| value.abs() > 1e-6) {
        let normalized = ((degrees % 360.0) + 360.0) % 360.0;
        if (normalized - 90.0).abs() < 1e-4 {
            filters.push("transpose=1".into());
        } else if (normalized - 270.0).abs() < 1e-4 {
            filters.push("transpose=2".into());
        } else if (normalized - 180.0).abs() < 1e-4 {
            filters.push("hflip,vflip".into());
        } else {
            let radians = degrees.to_radians();
            filters.push(format!(
                "rotate={radians:.6}:ow=rotw({radians:.6}):oh=roth({radians:.6}):fillcolor=black"
            ));
        }
    }
    if let Some(res) = resolution {
        filters.push(format!(
            "scale='if(lte(min(iw,ih),{res}),iw,if(lte(iw,ih),{res},-2))':'if(lte(min(iw,ih),{res}),ih,if(lte(iw,ih),-2,{res}))'"
        ));
    }
    (!filters.is_empty()).then(|| filters.join(","))
}

async fn probe_metadata(
    ctx: &ToolContext,
    ffprobe: &Path,
    path: &Path,
) -> Result<VideoMetadata, ToolError> {
    let mut command = miniq_local::subprocess::async_command(ffprobe);
    command
        .args([
            "-v",
            "error",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
        ])
        .arg(path);
    let stdout = run_media_command(ctx, "ffprobe", &mut command).await?;
    parse_ffprobe_metadata(&stdout)
}

fn parse_ffprobe_metadata(stdout: &[u8]) -> Result<VideoMetadata, ToolError> {
    let doc: Value =
        serde_json::from_slice(stdout).map_err(|e| failed(format!("invalid ffprobe JSON: {e}")))?;
    let streams = doc
        .get("streams")
        .and_then(Value::as_array)
        .ok_or_else(|| failed("ffprobe output missing streams"))?;
    let video_stream = streams
        .iter()
        .find(|stream| stream.get("codec_type").and_then(Value::as_str) == Some("video"))
        .ok_or_else(|| ToolError::InvalidInput("file does not contain a video stream".into()))?;
    let has_audio = streams
        .iter()
        .any(|stream| stream.get("codec_type").and_then(Value::as_str) == Some("audio"));

    let raw_width = video_stream
        .get("width")
        .and_then(Value::as_u64)
        .filter(|value| *value > 0)
        .ok_or_else(|| failed("ffprobe did not report video width"))? as u32;
    let raw_height = video_stream
        .get("height")
        .and_then(Value::as_u64)
        .filter(|value| *value > 0)
        .ok_or_else(|| failed("ffprobe did not report video height"))? as u32;
    let (width, height) = if swaps_dimensions(video_stream) {
        (raw_height, raw_width)
    } else {
        (raw_width, raw_height)
    };

    let duration_seconds = parse_duration(video_stream)
        .or_else(|| doc.get("format").and_then(parse_duration))
        .filter(|value| value.is_finite() && *value > 0.0)
        .ok_or_else(|| failed("ffprobe did not report a positive video duration"))?;

    let source_fps = video_stream
        .get("avg_frame_rate")
        .and_then(Value::as_str)
        .and_then(parse_rate)
        .or_else(|| {
            video_stream
                .get("r_frame_rate")
                .and_then(Value::as_str)
                .and_then(parse_rate)
        });

    Ok(VideoMetadata {
        duration_seconds: round_ms(duration_seconds),
        width,
        height,
        source_fps: source_fps.map(|fps| (fps * 1000.0).round() / 1000.0),
        has_audio,
    })
}

fn parse_duration(node: &Value) -> Option<f64> {
    node.get("duration")
        .and_then(|value| match value {
            Value::Number(num) => num.as_f64(),
            Value::String(text) => text.trim().parse::<f64>().ok(),
            _ => None,
        })
        .filter(|value| value.is_finite() && *value > 0.0)
}

fn parse_rate(text: &str) -> Option<f64> {
    let (num, den) = text.split_once('/')?;
    let num: f64 = num.trim().parse().ok()?;
    let den: f64 = den.trim().parse().ok()?;
    if den <= 0.0 || num <= 0.0 {
        return None;
    }
    let fps = num / den;
    (fps.is_finite() && fps > 0.0).then_some(fps)
}

fn swaps_dimensions(stream: &Value) -> bool {
    let rotation = stream
        .pointer("/tags/rotate")
        .and_then(|value| value.as_str()?.trim().parse::<i32>().ok())
        .or_else(|| {
            stream
                .get("side_data_list")
                .and_then(Value::as_array)?
                .iter()
                .find_map(|entry| entry.get("rotation").and_then(Value::as_i64))
                .map(|value| value as i32)
        });
    rotation.is_some_and(|deg| deg.abs() % 180 == 90)
}

async fn extract_frame_png(
    ctx: &ToolContext,
    ffmpeg: &Path,
    path: &Path,
    seek_seconds: f64,
    filter: Option<&str>,
) -> Result<Vec<u8>, ToolError> {
    let mut command = miniq_local::subprocess::async_command(ffmpeg);
    command
        .args(["-v", "error", "-ss", &format!("{seek_seconds:.6}"), "-i"])
        .arg(path)
        .args(["-frames:v", "1"]);
    if let Some(filter) = filter {
        command.args(["-vf", filter]);
    }
    command.args(["-f", "image2pipe", "-vcodec", "png", "pipe:1"]);
    let bytes = run_media_command(ctx, "ffmpeg", &mut command).await?;
    if bytes.is_empty() {
        return Err(failed(format!(
            "ffmpeg extracted an empty frame at {seek_seconds:.3}s"
        )));
    }
    Ok(bytes)
}

async fn extract_audio_wav(
    ctx: &ToolContext,
    ffmpeg: &Path,
    path: &Path,
    window_start: f64,
    window_end: f64,
) -> Result<Vec<u8>, ToolError> {
    let duration = window_end - window_start;
    let mut command = miniq_local::subprocess::async_command(ffmpeg);
    command.args(["-v", "error"]);
    if window_start > 0.0 {
        command.args(["-ss", &format!("{window_start:.6}")]);
    }
    command.arg("-i").arg(path).args([
        "-t",
        &format!("{duration:.6}"),
        "-vn",
        "-ac",
        "1",
        "-ar",
        &AUDIO_SAMPLE_RATE_HZ.to_string(),
        "-c:a",
        "pcm_s16le",
        "-f",
        "wav",
        "pipe:1",
    ]);
    let wav = run_media_command(ctx, "ffmpeg", &mut command).await?;
    if wav.len() <= 44 {
        return Err(failed("ffmpeg extracted an empty audio clip"));
    }
    Ok(wav)
}

pub(crate) async fn run_media_command(
    ctx: &ToolContext,
    program: &str,
    command: &mut Command,
) -> Result<Vec<u8>, ToolError> {
    command.env("LC_ALL", "C").kill_on_drop(true);
    let result = tokio::select! {
        _ = ctx.cancellation.cancelled() => return Err(failed("video inspection cancelled")),
        result = tokio::time::timeout(COMMAND_TIMEOUT, command.output()) => result,
    }
    .map_err(|_| failed(format!("{program} timed out after 60s")))?
    .map_err(|error| {
        failed(format!(
            "{program} could not run: {error}. Install FFmpeg (macOS: brew install ffmpeg; Debian/Ubuntu: apt install ffmpeg; Windows: winget install Gyan.FFmpeg and ensure ffmpeg/ffprobe are on PATH)."
        ))
    })?;
    if !result.status.success() {
        return Err(failed(format!(
            "{program} failed: {}",
            String::from_utf8_lossy(&result.stderr).trim()
        )));
    }
    Ok(result.stdout)
}
