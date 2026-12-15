//! Managed FFmpeg / FFprobe auto-provisioning.
//!
//! Resolves `ffmpeg` and `ffprobe` from PATH or `<data_dir>/bin`, and when
//! absent downloads pinned, SHA-256-verified static binaries into
//! `<data_dir>/bin` so desktop users get video inspection out of the box
//! without bloating the installer.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use flate2::read::GzDecoder;
use fs2::FileExt;
use futures_util::StreamExt;
use sha2::{Digest, Sha256};
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

use crate::router::{ToolContext, ToolError};

const QINIU_BASE_URL: &str = "https://oss.zaiwen.top/releases/miniq/ffmpeg-static/b6.1.1";
const GITHUB_BASE_URL: &str =
    "https://github.com/eugeneware/ffmpeg-static/releases/download/b6.1.1";
const MAX_ARCHIVE_BYTES: usize = 100 * 1024 * 1024;
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FfmpegPaths {
    pub ffmpeg: PathBuf,
    pub ffprobe: PathBuf,
}

#[derive(Debug, Clone, Copy)]
struct AssetSpec<'a> {
    archive_name: &'a str,
    sha256: &'a str,
    binary_name: &'a str,
}

#[derive(Debug, Clone, Copy)]
struct PlatformRelease<'a> {
    ffmpeg: AssetSpec<'a>,
    ffprobe: AssetSpec<'a>,
}

fn current_platform_release() -> Option<PlatformRelease<'static>> {
    platform_release(std::env::consts::OS, std::env::consts::ARCH)
}

fn platform_release(os: &str, arch: &str) -> Option<PlatformRelease<'static>> {
    match (os, arch) {
        ("windows", "x86_64") => Some(PlatformRelease {
            ffmpeg: AssetSpec {
                archive_name: "ffmpeg-win32-x64.gz",
                sha256: "8883a3dffbd0a16cf4ef95206ea05283f78908dbfb118f73c83f4951dcc06d77",
                binary_name: "ffmpeg.exe",
            },
            ffprobe: AssetSpec {
                archive_name: "ffprobe-win32-x64.gz",
                sha256: "f309e6223ad89d2fe54bccd420a7709b66fd27540674e92309578ed491a43c8d",
                binary_name: "ffprobe.exe",
            },
        }),
        ("macos", "aarch64") => Some(PlatformRelease {
            ffmpeg: AssetSpec {
                archive_name: "ffmpeg-darwin-arm64.gz",
                sha256: "8923876afa8db5585022d7860ec7e589af192f441c56793971276d450ed3bbfa",
                binary_name: "ffmpeg",
            },
            ffprobe: AssetSpec {
                archive_name: "ffprobe-darwin-arm64.gz",
                sha256: "d986a8ec7b030899fe66a8a288ed809a3543338705a3ce178cfb85869c5d80be",
                binary_name: "ffprobe",
            },
        }),
        ("macos", "x86_64") => Some(PlatformRelease {
            ffmpeg: AssetSpec {
                archive_name: "ffmpeg-darwin-x64.gz",
                sha256: "929b375c1182d956c51f7ac25e0b2b0411fb01f6f407aa15c9758efeb4242106",
                binary_name: "ffmpeg",
            },
            ffprobe: AssetSpec {
                archive_name: "ffprobe-darwin-x64.gz",
                sha256: "d4da574d6e2e197bd259b47d69cf262df9e312af24ad960444f6d806d3d4c186",
                binary_name: "ffprobe",
            },
        }),
        ("linux", "x86_64") => Some(PlatformRelease {
            ffmpeg: AssetSpec {
                archive_name: "ffmpeg-linux-x64.gz",
                sha256: "bfe8a8fc511530457b528c48d77b5737527b504a3797a9bc4866aeca69c2dffa",
                binary_name: "ffmpeg",
            },
            ffprobe: AssetSpec {
                archive_name: "ffprobe-linux-x64.gz",
                sha256: "25d9b6ccb05e3d9de9e04e31e2506d8dd7f9f0418981965ac6df12e8d3afd067",
                binary_name: "ffprobe",
            },
        }),
        ("linux", "aarch64") => Some(PlatformRelease {
            ffmpeg: AssetSpec {
                archive_name: "ffmpeg-linux-arm64.gz",
                sha256: "754a678672298bc68156adff58aa7385a592c2b30b1d0ae8750c45c915c4bac0",
                binary_name: "ffmpeg",
            },
            ffprobe: AssetSpec {
                archive_name: "ffprobe-linux-arm64.gz",
                sha256: "2ab6aba60ee84412dff9188720703376cb4e7aaf7e0b5e43aa8249f2acae5bf8",
                binary_name: "ffprobe",
            },
        }),
        _ => None,
    }
}

fn install_mutex() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

fn binary_filename(base: &str) -> String {
    if cfg!(windows) {
        format!("{base}.exe")
    } else {
        base.to_string()
    }
}

fn find_on_path(program: &str) -> Option<PathBuf> {
    let filename = binary_filename(program);
    let path_var = std::env::var_os("PATH")?;
    std::env::split_paths(&path_var)
        .map(|dir| dir.join(&filename))
        .find(|candidate| candidate.is_file())
}

/// Resolve `ffmpeg` and `ffprobe` if already installed on PATH or in `bin_dir`.
pub fn resolve_installed_ffmpeg(bin_dir: &Path) -> Option<FfmpegPaths> {
    let resolve_one = |name: &str| {
        find_on_path(name).or_else(|| {
            let managed = bin_dir.join(binary_filename(name));
            managed.is_file().then_some(managed)
        })
    };
    Some(FfmpegPaths {
        ffmpeg: resolve_one("ffmpeg")?,
        ffprobe: resolve_one("ffprobe")?,
    })
}

/// Ensure `ffmpeg` and `ffprobe` are ready for tool execution, downloading them
/// into miniQ's managed bin directory if needed.
pub(crate) async fn ensure_ffmpeg_ready(ctx: &ToolContext) -> Result<FfmpegPaths, ToolError> {
    let bin_dir = miniq_local::managed_bin_dir(&miniq_local::data_dir());
    ensure_managed_ffmpeg_in(&bin_dir, &ctx.cancellation)
        .await
        .map_err(ToolError::ExecutionFailed)
}

/// Ensure `ffmpeg` and `ffprobe` are available, auto-provisioning missing
/// binaries into `bin_dir` unless `MINIQ_DISABLE_AUTO_FFMPEG=1`.
pub async fn ensure_managed_ffmpeg_in(
    bin_dir: &Path,
    cancellation: &CancellationToken,
) -> Result<FfmpegPaths, String> {
    if let Some(paths) = resolve_installed_ffmpeg(bin_dir) {
        return Ok(paths);
    }
    if std::env::var("MINIQ_DISABLE_AUTO_FFMPEG")
        .is_ok_and(|value| matches!(value.trim(), "1" | "true" | "TRUE" | "yes"))
    {
        return Err(
            "ffmpeg/ffprobe not found and automatic installation is disabled by MINIQ_DISABLE_AUTO_FFMPEG"
                .into(),
        );
    }
    let release = current_platform_release().ok_or_else(|| {
        format!(
            "automatic FFmpeg installation is not configured for {}/{}; install ffmpeg and ffprobe on PATH",
            std::env::consts::OS,
            std::env::consts::ARCH
        )
    })?;
    let custom = std::env::var("MINIQ_FFMPEG_BASE_URL").ok();
    let sources = download_sources(custom.as_deref());
    install_release(bin_dir, release, &sources, cancellation, true).await
}

fn download_sources(custom: Option<&str>) -> Vec<&str> {
    match custom.unwrap_or_default().trim().trim_end_matches('/') {
        "" => vec![QINIU_BASE_URL, GITHUB_BASE_URL],
        // A private mirror may be required by network policy.
        url => vec![url],
    }
}

async fn install_release(
    bin_dir: &Path,
    release: PlatformRelease<'_>,
    sources: &[&str],
    cancellation: &CancellationToken,
    verify_exec: bool,
) -> Result<FfmpegPaths, String> {
    let _in_process = install_mutex().lock().await;
    if let Some(paths) = resolve_installed_ffmpeg(bin_dir) {
        return Ok(paths);
    }
    std::fs::create_dir_all(bin_dir)
        .map_err(|error| format!("create managed bin dir {}: {error}", bin_dir.display()))?;
    let lock_path = bin_dir.join(".ffmpeg-install.lock");
    let lock_file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(|error| format!("open FFmpeg install lock: {error}"))?;
    let lock_file = tokio::task::spawn_blocking(move || {
        lock_file
            .lock_exclusive()
            .map_err(|error| format!("lock FFmpeg install: {error}"))?;
        Ok::<File, String>(lock_file)
    })
    .await
    .map_err(|error| error.to_string())??;

    // Re-check after acquiring cross-process lock in case another process finished.
    let result = async {
        if let Some(paths) = resolve_installed_ffmpeg(bin_dir) {
            return Ok(paths);
        }
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(30))
            .timeout(DOWNLOAD_TIMEOUT)
            .user_agent("miniQ")
            .build()
            .map_err(|error| format!("build HTTP client: {error}"))?;

        let ffmpeg = ensure_asset(
            &client,
            bin_dir,
            sources,
            release.ffmpeg,
            cancellation,
            verify_exec,
        )
        .await?;
        let ffprobe = ensure_asset(
            &client,
            bin_dir,
            sources,
            release.ffprobe,
            cancellation,
            verify_exec,
        )
        .await?;
        Ok(FfmpegPaths { ffmpeg, ffprobe })
    }
    .await;

    let _ = lock_file.unlock();
    result
}

async fn ensure_asset(
    client: &reqwest::Client,
    bin_dir: &Path,
    sources: &[&str],
    asset: AssetSpec<'_>,
    cancellation: &CancellationToken,
    verify_exec: bool,
) -> Result<PathBuf, String> {
    let destination = bin_dir.join(asset.binary_name);
    if destination.is_file() {
        return Ok(destination);
    }
    let mut failures = Vec::new();
    for &source in sources {
        let url = format!("{source}/{}", asset.archive_name);
        let result = tokio::select! {
            biased;
            _ = cancellation.cancelled() => return Err("FFmpeg installation cancelled".into()),
            result = download_archive(client, bin_dir, &url, asset) => result,
        };
        let archive_path = match result {
            Ok(path) => path,
            Err(error) => {
                failures.push(format!("{url}: {error}"));
                continue;
            }
        };
        let bin_dir_owned = bin_dir.to_path_buf();
        let dest_owned = destination.clone();
        tokio::task::spawn_blocking(move || {
            extract_gzip_atomic(&archive_path, &bin_dir_owned, &dest_owned)
        })
        .await
        .map_err(|error| error.to_string())??;

        if verify_exec {
            smoke_test_binary(&destination, cancellation).await?;
        }
        return Ok(destination);
    }
    Err(failures.join("; "))
}

async fn download_archive(
    client: &reqwest::Client,
    bin_dir: &Path,
    url: &str,
    asset: AssetSpec<'_>,
) -> Result<tempfile::TempPath, String> {
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|error| error.without_url().to_string())?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status().as_u16()));
    }
    let mut archive_temp = tempfile::NamedTempFile::new_in(bin_dir)
        .map_err(|error| format!("create temporary archive: {error}"))?;
    let mut hasher = Sha256::new();
    let mut total_bytes = 0usize;
    let mut stream = response.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let bytes = chunk.map_err(|error| error.without_url().to_string())?;
        total_bytes = total_bytes
            .checked_add(bytes.len())
            .ok_or_else(|| "FFmpeg archive size overflow".to_string())?;
        if total_bytes > MAX_ARCHIVE_BYTES {
            return Err(format!(
                "FFmpeg archive {} exceeds {MAX_ARCHIVE_BYTES} bytes",
                asset.archive_name
            ));
        }
        hasher.update(&bytes);
        archive_temp
            .write_all(&bytes)
            .map_err(|error| format!("write temporary archive: {error}"))?;
    }
    archive_temp
        .flush()
        .map_err(|error| format!("flush temporary archive: {error}"))?;

    let digest = format!("{:x}", hasher.finalize());
    if digest != asset.sha256 {
        return Err(format!(
            "SHA-256 mismatch for {}: expected {}, got {digest}",
            asset.archive_name, asset.sha256
        ));
    }

    Ok(archive_temp.into_temp_path())
}

fn extract_gzip_atomic(
    archive_path: &Path,
    bin_dir: &Path,
    destination: &Path,
) -> Result<(), String> {
    let source = File::open(archive_path).map_err(|error| format!("open archive: {error}"))?;
    let mut decoder = GzDecoder::new(source);
    let mut out = tempfile::NamedTempFile::new_in(bin_dir)
        .map_err(|error| format!("create temporary binary: {error}"))?;
    io::copy(&mut decoder, &mut out).map_err(|error| format!("decompress archive: {error}"))?;
    out.flush()
        .map_err(|error| format!("flush decompressed binary: {error}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(out.path(), std::fs::Permissions::from_mode(0o755))
            .map_err(|error| format!("chmod binary: {error}"))?;
    }
    out.persist(destination)
        .map_err(|error| format!("install {}: {}", destination.display(), error.error))?;
    Ok(())
}

async fn smoke_test_binary(binary: &Path, cancellation: &CancellationToken) -> Result<(), String> {
    let mut cmd = miniq_local::subprocess::async_command(binary);
    cmd.arg("-version").env("LC_ALL", "C").kill_on_drop(true);
    let output = tokio::select! {
        _ = cancellation.cancelled() => return Err("FFmpeg verification cancelled".into()),
        output = tokio::time::timeout(Duration::from_secs(15), cmd.output()) => output,
    }
    .map_err(|_| format!("{} -version timed out", binary.display()))?
    .map_err(|error| format!("run {}: {error}", binary.display()))?;
    if !output.status.success() {
        let _ = std::fs::remove_file(binary);
        return Err(format!(
            "{} failed verification: {}",
            binary.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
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
            &[&base_url],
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
            &[&base_url],
            &CancellationToken::new(),
            false,
        )
        .await
        .unwrap_err();
        assert!(err.contains("SHA-256 mismatch"), "{err}");
        assert!(!bad_dir.join(release.ffmpeg.binary_name).exists());

        server.abort();
    }
}
