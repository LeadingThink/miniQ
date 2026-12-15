use super::*;

#[test]
fn parses_ffprobe_metadata_and_handles_portrait_rotation() {
    let raw = br#"{
        "streams": [
            {
                "codec_type": "video",
                "width": 1280,
                "height": 720,
                "avg_frame_rate": "30/1",
                "duration": "17.966667",
                "side_data_list": [{"rotation": -90}]
            },
            {
                "codec_type": "audio",
                "codec_name": "aac"
            }
        ],
        "format": {"duration": "17.985"}
    }"#;
    let meta = parse_ffprobe_metadata(raw).unwrap();
    assert_eq!(meta.width, 720);
    assert_eq!(meta.height, 1280);
    assert_eq!(meta.duration_seconds, 17.967);
    assert_eq!(meta.source_fps, Some(30.0));
    assert!(meta.has_audio);
}

#[test]
fn plans_overview_and_paginated_dense_sampling_without_silent_loss() {
    let meta = VideoMetadata {
        duration_seconds: 18.0,
        width: 720,
        height: 1280,
        source_fps: Some(30.0),
        has_audio: true,
    };

    let overview: VideoVisualInput = parse_input(json!({"path": "clip.mp4"})).unwrap();
    let plan = plan_frames(&overview, &meta).unwrap();
    assert_eq!(plan.timestamps.len(), 10);
    assert!(plan.next_start.is_none());
    assert!(plan.selection_complete);
    assert_eq!(plan.timestamps[0], 0.0);
    assert!(plan.timestamps[9] < 18.0);

    let dense: VideoVisualInput = parse_input(json!({
        "path": "clip.mp4",
        "start": 1.0,
        "end": 5.0,
        "fps": 2.0,
        "maxFrames": 3
    }))
    .unwrap();
    let page1 = plan_frames(&dense, &meta).unwrap();
    assert_eq!(page1.timestamps, vec![1.0, 1.5, 2.0]);
    assert_eq!(page1.next_start, Some(2.5));
    assert!(!page1.selection_complete);

    let single_window: VideoVisualInput = parse_input(json!({
        "path": "clip.mp4",
        "start": 1.6,
        "end": 1.7,
        "fps": 1.0
    }))
    .unwrap();
    let single = plan_frames(&single_window, &meta).unwrap();
    assert_eq!(single.timestamps, vec![1.6]);
    assert!(single.next_start.is_none());
    assert!(single.selection_complete);
}

#[test]
fn builds_expected_crop_rotate_and_scale_filters() {
    let crop = VideoCrop {
        x: 0.25,
        y: 0.5,
        width: 0.5,
        height: 0.25,
    };
    let filter = build_video_filter(Some(crop), Some(90.0), Some(720)).unwrap();
    assert!(filter.contains("crop="));
    assert!(filter.contains("transpose=1"));
    assert!(filter.contains("scale="));
    assert!(build_video_filter(None, None, None).is_none());

    let arbitrary = build_video_filter(None, Some(-30.0), None).unwrap();
    assert!(arbitrary.starts_with("rotate="));
}

#[test]
fn formats_timestamps_consistently() {
    assert_eq!(format_timestamp(1.6), "00:01.600");
    assert_eq!(format_timestamp(65.125), "01:05.125");
    assert_eq!(format_timestamp(3661.0), "01:01:01.000");
}

#[tokio::test]
async fn rejects_invalid_inputs_and_sandbox_escapes() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ToolContext::new(dir.path().into()).with_observations(dir.path().join("obs"));
    for bad in [
        json!({"path": "clip.mp4", "maxFrames": 0}),
        json!({"path": "clip.mp4", "maxFrames": 17}),
        json!({"path": "clip.mp4", "start": -1.0}),
        json!({"path": "clip.mp4", "start": 5.0, "end": 4.0}),
        json!({"path": "clip.mp4", "fps": 0.0}),
        json!({"path": "clip.mp4", "fps": 60.0}),
        json!({"path": "clip.mp4", "resolution": 32}),
        json!({"path": "clip.mp4", "crop": {"x": 0.8, "y": 0.0, "width": 0.5, "height": 0.5}}),
        json!({"path": "clip.mp4", "rotate": 270.0}),
    ] {
        assert!(
            matches!(
                ViewVideoTool.execute(&ctx, bad).await,
                Err(ToolError::InvalidInput(_))
            ),
            "expected InvalidInput"
        );
    }
    assert!(matches!(
        ViewVideoTool
            .execute(&ctx, json!({"path": "../secret.mp4"}))
            .await,
        Err(ToolError::SandboxDenied(_))
    ));
}

#[test]
fn output_images_preserves_frame_order_and_detail_level() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = ToolContext::new(dir.path().into()).with_observations(dir.path().join("obs"));
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::new(8, 8)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let first = observation::save(&ctx, png.get_ref()).unwrap();
    let second = observation::save(&ctx, png.get_ref()).unwrap();

    let preview_out = json!({
        "detail": "high",
        "frames": [
            {"index": 0, "timestampSeconds": 0.0, "screenshot": first},
            {"index": 1, "timestampSeconds": 2.0, "screenshot": second}
        ]
    });
    let preview_imgs = ViewVideoTool.output_images(&ctx, &preview_out);
    assert_eq!(preview_imgs.len(), 2);
    assert!(preview_imgs
        .iter()
        .all(|img| img.detail == ImageDetail::Preview));

    let original_out = json!({
        "detail": "original",
        "frames": [{"index": 0, "timestampSeconds": 1.6, "screenshot": first}]
    });
    let original_imgs = ViewVideoTool.output_images(&ctx, &original_out);
    assert_eq!(original_imgs.len(), 1);
    assert_eq!(original_imgs[0].detail, ImageDetail::High);

    let saved_audio = observation::save_audio(&ctx, b"RIFFmockwavdata").unwrap();
    let audio_out = json!({
        "audio": {
            "id": saved_audio["id"],
            "mimeType": "audio/wav",
            "format": "wav",
            "label": "Audio samples [0, 12000) at 24000 Hz (window 0.000s..0.500s)."
        }
    });
    let audios = ViewVideoTool.output_audios(&ctx, &audio_out);
    assert_eq!(audios.len(), 1);
    assert_eq!(audios[0].format, "wav");
    assert_eq!(
        audios[0].label.as_deref(),
        Some("Audio samples [0, 12000) at 24000 Hz (window 0.000s..0.500s).")
    );
}

#[tokio::test]
#[ignore = "downloads or uses ffmpeg/ffprobe; explicitly run for end-to-end video integration"]
async fn actual_video_extracts_metadata_and_timestamped_frames() {
    let dir = tempfile::tempdir().unwrap();
    let clip = dir.path().join("fixture.mp4");
    let ctx = ToolContext::new(dir.path().into()).with_observations(dir.path().join("obs"));
    let binaries = crate::media_binaries::ensure_ffmpeg_ready(&ctx)
        .await
        .unwrap();
    let status = miniq_local::subprocess::async_command(&binaries.ffmpeg)
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=3:size=320x240:rate=10",
            "-pix_fmt",
            "yuv420p",
        ])
        .arg(&clip)
        .status()
        .await
        .unwrap();
    assert!(status.success());

    let meta = ViewVideoTool
        .execute(&ctx, json!({"path": "fixture.mp4", "modalities": []}))
        .await
        .unwrap();
    assert_eq!(meta["kind"], "video_metadata");
    assert_eq!(meta["metadata"]["width"], 320);
    assert_eq!(meta["metadata"]["height"], 240);

    let frames = ViewVideoTool
        .execute(
            &ctx,
            json!({"path": "fixture.mp4", "start": 0.5, "end": 2.5, "fps": 1.0, "original": true}),
        )
        .await
        .unwrap();
    assert_eq!(frames["frameCount"], 2);
    assert_eq!(ViewVideoTool.output_images(&ctx, &frames).len(), 2);
}
