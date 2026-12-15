use super::*;
use axum::{routing::get, Router};
use flate2::{write::GzEncoder, Compression};

fn gzip_with_sha256(payload: &[u8]) -> (Vec<u8>, String) {
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(payload).unwrap();
    let gz = encoder.finish().unwrap();
    let digest = format!("{:x}", Sha256::digest(&gz));
    (gz, digest)
}

#[test]
fn resolves_all_supported_desktop_platforms() {
    for (os, arch) in [
        ("windows", "x86_64"),
        ("macos", "aarch64"),
        ("macos", "x86_64"),
        ("linux", "x86_64"),
        ("linux", "aarch64"),
    ] {
        let release = platform_release(os, arch).expect("supported platform");
        assert_eq!(release.ffmpeg.sha256.len(), 64);
        assert_eq!(release.ffprobe.sha256.len(), 64);
        assert!(release.ffmpeg.archive_name.ends_with(".gz"));
        assert!(release.ffprobe.archive_name.ends_with(".gz"));
    }
    assert!(platform_release("freebsd", "x86_64").is_none());
}

#[tokio::test]
async fn downloads_verifies_and_extracts_managed_binaries() {
    let (ffmpeg_gz, ffmpeg_sha) = gzip_with_sha256(b"fake-ffmpeg-binary");
    let (ffprobe_gz, ffprobe_sha) = gzip_with_sha256(b"fake-ffprobe-binary");
    let ffmpeg_body = ffmpeg_gz.clone();
    let ffprobe_body = ffprobe_gz.clone();
    let app = Router::new()
        .route("/mirror/ffmpeg.gz", get(|| async { "corrupt" }))
        .route(
            "/ffmpeg.gz",
            get(move || {
                let body = ffmpeg_body.clone();
                async move { body }
            }),
        )
        .route(
            "/ffprobe.gz",
            get(move || {
                let body = ffprobe_body.clone();
                async move { body }
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let mirror = format!("{base_url}/mirror");
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let dir = tempfile::tempdir().unwrap();
    let bin_dir = dir.path().join("bin");
    let release = PlatformRelease {
        ffmpeg: AssetSpec {
            archive_name: "ffmpeg.gz",
            sha256: &ffmpeg_sha,
            binary_name: if cfg!(windows) {
                "ffmpeg.exe"
            } else {
                "ffmpeg"
            },
        },
        ffprobe: AssetSpec {
            archive_name: "ffprobe.gz",
            sha256: &ffprobe_sha,
            binary_name: if cfg!(windows) {
                "ffprobe.exe"
            } else {
                "ffprobe"
            },
        },
    };
    let paths = install_release(
        &bin_dir,
        release,
        // The mirror returns corrupt bytes for one file and 404 for the other.
        &[&mirror, &base_url],
        &CancellationToken::new(),
        false,
    )
    .await
    .unwrap();
    assert_eq!(std::fs::read(&paths.ffmpeg).unwrap(), b"fake-ffmpeg-binary");
    assert_eq!(
        std::fs::read(&paths.ffprobe).unwrap(),
        b"fake-ffprobe-binary"
    );

    // Tampered digest must be rejected without writing destination.
    let bad_dir = dir.path().join("bad-bin");
    let bad_release = PlatformRelease {
        ffmpeg: AssetSpec {
            sha256: "0000000000000000000000000000000000000000000000000000000000000000",
            ..release.ffmpeg
        },
        ..release
    };
    let err = install_release(
        &bad_dir,
        bad_release,
        &[&mirror, &base_url],
        &CancellationToken::new(),
        false,
    )
    .await
    .unwrap_err();
    assert!(err.contains("SHA-256 mismatch"), "{err}");
    assert!(err.contains(&format!("{mirror}/ffmpeg.gz")));
    assert!(err.contains(&format!("{base_url}/ffmpeg.gz")));
    assert!(!bad_dir.join(release.ffmpeg.binary_name).exists());

    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let err = install_release(&bad_dir, release, &[&mirror, &base_url], &cancelled, false)
        .await
        .unwrap_err();
    assert!(err.contains("cancelled"));
    assert!(!bad_dir.join(release.ffmpeg.binary_name).exists());

    server.abort();
}

#[test]
fn defaults_to_qiniu_but_respects_exclusive_overrides() {
    assert_eq!(download_sources(None), [QINIU_BASE_URL, GITHUB_BASE_URL]);
    assert_eq!(download_sources(Some(" ")), download_sources(None));
    assert_eq!(
        download_sources(Some(" https://internal.example/tools/ ")),
        ["https://internal.example/tools"]
    );
}

#[tokio::test]
async fn inspection_distinguishes_missing_from_broken_without_deleting_files() {
    assert_eq!(inspect_binary("ffprobe", None).await, BinaryStatus::Missing);
    let file = tempfile::NamedTempFile::new().unwrap();
    assert_eq!(
        inspect_binary("ffmpeg", Some(file.path().into())).await,
        BinaryStatus::Unusable
    );
    assert!(file.path().exists());
}

#[tokio::test]
async fn inspection_reports_installing_without_waiting_for_the_download() {
    let _guard = install_mutex().lock().await;
    assert_eq!(
        video_tools_status().await,
        serde_json::json!({"installing": true})
    );
}

#[tokio::test]
#[ignore = "Downloads and runs pinned FFmpeg and FFprobe from the public Qiniu mirror"]
async fn qiniu_install_smoke_test() {
    let dir = tempfile::tempdir().unwrap();
    let release = current_platform_release().expect("supported platform");
    let paths = install_release(
        dir.path(),
        release,
        &[QINIU_BASE_URL],
        &CancellationToken::new(),
        true,
    )
    .await
    .unwrap();
    assert_eq!(paths.ffmpeg, dir.path().join(release.ffmpeg.binary_name));
    assert_eq!(paths.ffprobe, dir.path().join(release.ffprobe.binary_name));
    for (name, path) in [("ffmpeg", paths.ffmpeg), ("ffprobe", paths.ffprobe)] {
        assert!(matches!(
            inspect_binary(name, Some(path)).await,
            BinaryStatus::Ready { .. }
        ));
    }
}
