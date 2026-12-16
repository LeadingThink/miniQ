//! Read-only, revocable loopback origins for HTML resources and individual videos.

use std::collections::HashMap;
use std::fs::File;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::extract::{Path as RoutePath, State};
use axum::http::{header, HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{routing::get, Router};
use futures_util::StreamExt;
use tokio_util::sync::CancellationToken;

#[derive(Default)]
pub struct Previews {
    listeners: Mutex<HashMap<String, CancellationToken>>,
    lifetime: CancellationToken,
}

/// Each page owns a separate group of video listeners. HTML uses its own registry.
#[derive(Default)]
pub struct VideoPages(Mutex<HashMap<String, Arc<Previews>>>);

impl VideoPages {
    pub fn page(&self, label: &str) -> Result<Arc<Previews>, String> {
        let mut pages = self.0.lock().map_err(|_| "Video preview lock poisoned")?;
        Ok(pages.entry(label.to_owned()).or_default().clone())
    }

    pub fn unload(&self, label: &str) {
        if let Some(page) = self
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(label)
        {
            // This also invalidates opens still awaiting file I/O or a port.
            page.lifetime.cancel();
        }
    }
}

#[derive(serde::Serialize)]
pub struct PreviewHandle {
    id: String,
    url: String,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VideoPreviewHandle {
    #[serde(flatten)]
    handle: PreviewHandle,
    path: String,
    mime_type: &'static str,
    size: u64,
}

#[derive(Clone)]
enum Scope {
    Html {
        root: PathBuf,
        network: bool,
    },
    Video {
        path: PathBuf,
        file: Arc<File>,
        mime_type: &'static str,
    },
}

#[derive(Clone)]
struct Grant {
    id: String,
    scope: Scope,
    origin: String,
    cancelled: CancellationToken,
}

impl Previews {
    pub async fn open_html(
        &self,
        path: &str,
        workspace: &str,
        network: bool,
    ) -> Result<PreviewHandle, String> {
        let file = miniq_local::files::resolve_file(path, workspace)?;
        if !matches!(
            file.extension()
                .and_then(|value| value.to_str())
                .map(str::to_ascii_lowercase)
                .as_deref(),
            Some("html" | "htm")
        ) {
            return Err("HTML preview requires an HTML file".into());
        }
        // Only this document's directory is exposed, never the whole workspace.
        let root = file
            .parent()
            .ok_or("HTML file has no parent directory")?
            .to_owned();
        self.serve(&file, Scope::Html { root, network }).await
    }

    pub async fn open_video(
        &self,
        path: &str,
        workspace: &str,
    ) -> Result<VideoPreviewHandle, String> {
        let path = miniq_local::files::resolve_file(path, workspace)?;
        let ("video", mime_type) = miniq_local::files::preview_format(&path) else {
            return Err("Video preview requires a video file".into());
        };
        let canonical = path.to_str().ok_or("Video path is not UTF-8")?.to_owned();
        let mut options = tokio::fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        #[cfg(windows)]
        options.custom_flags(0x0020_0000); // FILE_FLAG_OPEN_REPARSE_POINT
        let file = options
            .open(&path)
            .await
            .map_err(|error| error.to_string())?;
        let metadata = file.metadata().await.map_err(|error| error.to_string())?;
        if !metadata.is_file() || dunce::canonicalize(&path).ok().as_ref() != Some(&path) {
            return Err("Video path changed while opening".into());
        }
        let scope = Scope::Video {
            path: path.clone(),
            file: Arc::new(file.into_std().await),
            mime_type,
        };
        Ok(VideoPreviewHandle {
            handle: self.serve(&path, scope).await?,
            path: canonical,
            mime_type,
            size: metadata.len(),
        })
    }

    async fn serve(&self, file: &Path, scope: Scope) -> Result<PreviewHandle, String> {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|error| error.to_string())?;
        let origin = format!(
            "http://{}",
            listener.local_addr().map_err(|error| error.to_string())?
        );
        let id = uuid::Uuid::new_v4().to_string();
        let mut url = tauri::Url::parse(&origin).map_err(|error| error.to_string())?;
        url.path_segments_mut()
            .map_err(|_| "invalid preview origin")?
            .push(&id)
            .push(
                file.file_name()
                    .and_then(|name| name.to_str())
                    .ok_or("Preview filename is not UTF-8")?,
            );
        let cancelled = self.lifetime.child_token();
        if cancelled.is_cancelled() {
            return Err("Preview page unloaded".into());
        }
        let grant = Grant {
            id: id.clone(),
            scope,
            origin,
            cancelled: cancelled.clone(),
        };
        self.listeners
            .lock()
            .map_err(|_| "Preview lock poisoned")?
            .insert(id.clone(), cancelled.clone());
        tauri::async_runtime::spawn(async move {
            let _ = axum::serve(listener, router(grant))
                .with_graceful_shutdown(cancelled.cancelled_owned())
                .await;
        });
        Ok(PreviewHandle {
            id,
            url: url.to_string(),
        })
    }

    pub fn close(&self, id: &str) -> Result<(), String> {
        if let Some(cancelled) = self
            .listeners
            .lock()
            .map_err(|_| "Preview lock poisoned")?
            .remove(id)
        {
            cancelled.cancel();
        }
        Ok(())
    }
}

impl Drop for Previews {
    fn drop(&mut self) {
        self.lifetime.cancel();
    }
}

fn router(grant: Grant) -> Router {
    Router::new()
        .route("/{id}/{*path}", get(resource))
        .with_state(Arc::new(grant))
}

fn html_resource_path(root: &Path, path: &str) -> Result<PathBuf, StatusCode> {
    let relative = Path::new(path);
    if path.contains('\\')
        || !relative
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
    {
        return Err(StatusCode::FORBIDDEN);
    }
    let file = dunce::canonicalize(root.join(relative)).map_err(|_| StatusCode::NOT_FOUND)?;
    if !file.starts_with(root) || !file.is_file() {
        return Err(StatusCode::FORBIDDEN);
    }
    let extension = file
        .extension()
        .and_then(|part| part.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !matches!(
        extension.as_str(),
        "html"
            | "htm"
            | "css"
            | "js"
            | "mjs"
            | "json"
            | "csv"
            | "txt"
            | "wasm"
            | "png"
            | "jpg"
            | "jpeg"
            | "gif"
            | "webp"
            | "svg"
            | "ico"
            | "avif"
            | "woff"
            | "woff2"
            | "ttf"
            | "otf"
            | "mp4"
            | "webm"
            | "mov"
            | "mp3"
            | "wav"
            | "m4a"
            | "ogg"
            | "pdf"
    ) {
        return Err(StatusCode::FORBIDDEN);
    }
    Ok(file)
}

fn policy(grant: &Grant) -> String {
    let Scope::Html { network, .. } = grant.scope else {
        return "sandbox; default-src 'none'".into();
    };
    let sources = format!(
        "{}{}",
        grant.origin,
        if network { " https: http:" } else { "" }
    );
    format!("sandbox allow-scripts; default-src 'none'; script-src 'unsafe-inline' 'unsafe-eval' {sources}; style-src 'unsafe-inline' {sources}; img-src data: blob: {sources}; font-src data: {sources}; media-src blob: {sources}; connect-src {sources}; object-src 'none'; frame-src 'none'; base-uri 'none'; form-action 'none'")
}

fn open_resource(scope: &Scope, requested: &str) -> Result<(Arc<File>, String), StatusCode> {
    match scope {
        Scope::Html { root, .. } => {
            let path = html_resource_path(root, requested)?;
            let mime = mime_guess::from_path(&path).first_or_octet_stream();
            let file = File::open(path).map_err(|_| StatusCode::NOT_FOUND)?;
            Ok((Arc::new(file), mime.to_string()))
        }
        Scope::Video {
            path,
            file,
            mime_type,
        } => {
            // Match the exact decoded name before touching the filesystem. Even an
            // alias to the same file is outside the URL's authority.
            if path.file_name().and_then(|name| name.to_str()) != Some(requested)
                || dunce::canonicalize(path).ok().as_ref() != Some(path)
            {
                return Err(StatusCode::FORBIDDEN);
            }
            Ok((file.clone(), (*mime_type).into()))
        }
    }
}

// Concurrent range requests use independent offsets on the pinned handle. Never
// reopen a video by name, even if a link or replacement appears mid-stream.
fn stream_body(file: Arc<File>, start: u64, length: u64, cancelled: CancellationToken) -> Body {
    let end = start + length;
    let stream =
        futures_util::stream::try_unfold((file, start), move |(file, offset)| async move {
            if offset == end {
                return Ok::<_, std::io::Error>(None);
            }
            tokio::task::spawn_blocking(move || {
                let mut chunk = vec![0; (end - offset).min(64 * 1024) as usize];
                #[cfg(unix)]
                let count = std::os::unix::fs::FileExt::read_at(&*file, &mut chunk, offset)?;
                #[cfg(windows)]
                let count = std::os::windows::fs::FileExt::seek_read(&*file, &mut chunk, offset)?;
                if count == 0 {
                    return Err(std::io::ErrorKind::UnexpectedEof.into());
                }
                chunk.truncate(count);
                Ok(Some((chunk, (file, offset + count as u64))))
            })
            .await?
        });
    Body::from_stream(stream.take_until(cancelled.cancelled_owned()))
}

async fn resource(
    State(grant): State<Arc<Grant>>,
    RoutePath((id, path)): RoutePath<(String, String)>,
    method: Method,
    headers: HeaderMap,
) -> Result<Response, StatusCode> {
    let expected_host = grant
        .origin
        .strip_prefix("http://")
        .ok_or(StatusCode::INTERNAL_SERVER_ERROR)?;
    if headers
        .get(header::HOST)
        .and_then(|value| value.to_str().ok())
        != Some(expected_host)
    {
        return Err(StatusCode::FORBIDDEN);
    }
    if id != grant.id || grant.cancelled.is_cancelled() {
        return Err(StatusCode::NOT_FOUND);
    }
    let scope = grant.scope.clone();
    let (reader, mime, size) = tokio::task::spawn_blocking(move || {
        let (reader, mime) = open_resource(&scope, &path)?;
        let size = reader.metadata().map_err(|_| StatusCode::NOT_FOUND)?.len();
        Ok::<_, StatusCode>((reader, mime, size))
    })
    .await
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)??;
    let range = match headers.get(header::RANGE) {
        Some(value) => {
            let ranges = value
                .to_str()
                .ok()
                .filter(|value| {
                    !value.contains(',') && headers.get_all(header::RANGE).iter().count() == 1
                })
                .and_then(|value| http_range::HttpRange::parse(value, size).ok());
            match ranges.as_deref() {
                Some([range]) if range.length > 0 => Some(*range),
                _ => {
                    return Ok((
                        StatusCode::RANGE_NOT_SATISFIABLE,
                        [(header::CONTENT_RANGE, format!("bytes */{size}"))],
                    )
                        .into_response())
                }
            }
        }
        None => None,
    };
    let length = range.map_or(size, |range| range.length);
    let body = if method == Method::HEAD {
        Body::empty()
    } else {
        stream_body(
            reader,
            range.map_or(0, |range| range.start),
            length,
            grant.cancelled.clone(),
        )
    };
    let mut response = Response::builder()
        .status(if range.is_some() {
            StatusCode::PARTIAL_CONTENT
        } else {
            StatusCode::OK
        })
        .header(header::CONTENT_TYPE, mime)
        .header(header::CONTENT_LENGTH, length)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, "null")
        .header(header::CONTENT_SECURITY_POLICY, policy(&grant))
        .header("Referrer-Policy", "no-referrer")
        .header("X-Content-Type-Options", "nosniff");
    if let Some(range) = range {
        response = response.header(
            header::CONTENT_RANGE,
            format!(
                "bytes {}-{}/{size}",
                range.start,
                range.start + range.length - 1
            ),
        );
    }
    response
        .body(body)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

#[cfg(test)]
#[path = "html_preview/tests.rs"]
mod tests;
