//! Session-scoped artifact access and streaming transfers for browser and mobile clients.
pub(crate) mod access;
pub(crate) mod download;
mod transfer;
pub(crate) mod upload;
use super::common::{params, store_err};
use crate::state::AppState;
use base64::Engine;
use miniq_local::files::preview_format;
use miniq_protocol::{ErrorCode, RpcError};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};
pub(crate) use transfer::{
    check_transfer_revision, transfer_destination, transfer_source, Destination, TransferScope,
    MAX_TRANSFER_BYTES,
};

// Each chunk can use the existing encrypted object-storage data plane. Requests
// remain cancellable between chunks and never require one giant RPC response.
const CHUNK_BYTES: u64 = 3 * 1024 * 1024;
// Mobile previews and downloads travel through the relay, whose object store
// accepts 64 MiB per object. This is independent of the desktop panel limit.
const REMOTE_MAX_PREVIEW_BYTES: u64 = 64 * 1024 * 1024;
const PAGE_SIZE: usize = 100;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FileInput {
    session_id: String,
    path: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReadInput {
    session_id: String,
    path: String,
    revision: String,
    offset: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ListInput {
    session_id: String,
    #[serde(default)]
    path: String,
    #[serde(default)]
    after: Option<String>,
}

struct Scope {
    cwd: String,
    roots: Vec<String>,
}

fn scope(state: &AppState, session_id: &str) -> Result<Scope, RpcError> {
    let session = state.store.get_session(session_id).map_err(store_err)?;
    let workspace = state
        .store
        .get_workspace(&session.workspace_id)
        .map_err(store_err)?;
    Ok(Scope {
        cwd: session.working_directory,
        roots: std::iter::once(workspace.path)
            .chain(workspace.additional_paths)
            .collect(),
    })
}

fn invalid(error: impl std::fmt::Display) -> RpcError {
    RpcError::new(ErrorCode::InvalidParams, error.to_string())
}

pub(super) async fn describe(
    state: &AppState,
    raw: Option<Value>,
    remote: bool,
) -> Result<Value, RpcError> {
    let input: FileInput = params(raw)?;
    let scope = scope(state, &input.session_id)?;
    let state = state.clone();
    tokio::task::spawn_blocking(move || {
        let (path, file) =
            opened_session_file(&state, &scope, &input.session_id, &input.path, remote)?;
        let metadata = file.metadata().map_err(|e| e.to_string())?;
        let (kind, mime_type) = preview_format(&path);
        Ok::<_, String>(json!({"path":path, "kind":kind, "mimeType":mime_type,
            "size":metadata.len(), "revision":revision(&metadata)?,
            "chunkBytes":CHUNK_BYTES, "maxPreviewBytes":REMOTE_MAX_PREVIEW_BYTES}))
    })
    .await
    .map_err(invalid)?
    .map_err(invalid)
}

pub(super) async fn read(
    state: &AppState,
    raw: Option<Value>,
    remote: bool,
    allow_grant: bool,
) -> Result<Value, RpcError> {
    let input: ReadInput = params(raw)?;
    let scope = scope(state, &input.session_id)?;
    let state = state.clone();
    tokio::task::spawn_blocking(move || {
        let (path, file) =
            opened_session_file(&state, &scope, &input.session_id, &input.path, allow_grant)?;
        read_chunk(&path, file, &input, remote)
    })
    .await
    .map_err(invalid)?
    .map_err(invalid)
}

fn revision(metadata: &std::fs::Metadata) -> Result<String, String> {
    let modified = metadata
        .modified()
        .map_err(|e| e.to_string())?
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    Ok(format!("{}:{modified}", metadata.len()))
}

fn read_chunk(
    path: &Path,
    mut file: File,
    input: &ReadInput,
    remote: bool,
) -> Result<Value, String> {
    let metadata = file.metadata().map_err(|e| e.to_string())?;
    if remote
        && (!metadata.is_file()
            || metadata.len() > 256 * 1024
            || !matches!(preview_format(path).0, "text" | "markdown"))
    {
        return Err(
            "remote file.read only supports text files up to 256 KiB; use a file transfer".into(),
        );
    }
    if revision(&metadata)? != input.revision {
        return Err("文件已更新，请重新加载预览".into());
    }
    if input.offset > metadata.len() {
        return Err("文件读取位置无效".into());
    }
    file.seek(SeekFrom::Start(input.offset))
        .map_err(|e| e.to_string())?;
    let mut bytes = Vec::new();
    (&mut file)
        .take(CHUNK_BYTES.min(metadata.len() - input.offset))
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if revision(&file.metadata().map_err(|e| e.to_string())?)? != input.revision {
        return Err("文件在读取期间更新，请重新加载预览".into());
    }
    let next = input.offset + bytes.len() as u64;
    if next < metadata.len() && bytes.is_empty() {
        return Err("文件读取不完整".into());
    }
    Ok(
        json!({"offset":input.offset, "nextOffset":next, "totalBytes":metadata.len(),
        "revision":input.revision, "done":next == metadata.len(),
        "dataBase64":base64::engine::general_purpose::STANDARD.encode(bytes)}),
    )
}

pub(super) async fn list(state: &AppState, raw: Option<Value>) -> Result<Value, RpcError> {
    let input: ListInput = params(raw)?;
    let scope = scope(state, &input.session_id)?;
    tokio::task::spawn_blocking(move || list_directory(&scope, &input))
        .await
        .map_err(invalid)?
        .map_err(invalid)
}

fn list_directory(scope: &Scope, input: &ListInput) -> Result<Value, String> {
    let roots = canonical_roots(scope);
    if roots.is_empty() {
        return Err("当前会话未关联项目目录".into());
    }
    let normalized = normalize_windows_path(&input.path);
    let requested = if normalized.is_empty() {
        if scope.cwd.is_empty() {
            roots[0].clone()
        } else {
            PathBuf::from(&scope.cwd)
        }
    } else if Path::new(&normalized).is_absolute() || scope.cwd.is_empty() {
        PathBuf::from(&normalized)
    } else {
        Path::new(&scope.cwd).join(&normalized)
    };
    let path = dunce::canonicalize(requested).map_err(|e| e.to_string())?;
    if !path.is_dir() || !roots.iter().any(|root| path.starts_with(root)) {
        return Err("只能浏览当前会话的项目目录".into());
    }
    let mut entries = std::fs::read_dir(&path)
        .map_err(|e| e.to_string())?
        .map(|entry| entry.map_err(|e| e.to_string()))
        .collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(|entry| entry.file_name());
    let mut page = Vec::new();
    let mut next_cursor = None;
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        if is_staging_file(&entry.path()) {
            continue;
        }
        if input.after.as_ref().is_some_and(|after| &name <= after) {
            continue;
        }
        let metadata = match dunce::canonicalize(entry.path()) {
            Ok(canonical) => {
                if !roots.iter().any(|root| canonical.starts_with(root)) {
                    continue;
                }
                canonical.metadata()
            }
            Err(error) => Err(error),
        };
        if metadata
            .as_ref()
            .is_ok_and(|value| !value.is_dir() && !value.is_file())
        {
            continue;
        }
        if page.len() == PAGE_SIZE {
            next_cursor = page
                .last()
                .and_then(|entry: &Value| entry["name"].as_str())
                .map(str::to_owned);
            break;
        }
        let item = match metadata {
            Ok(metadata) => {
                json!({"name":name,"path":entry.path(),"directory":metadata.is_dir(),"size":metadata.len()})
            }
            Err(_) => {
                json!({"name":name,"path":entry.path(),"directory":false,"size":0,"unavailable":true})
            }
        };
        page.push(item);
    }
    let parent = path
        .parent()
        .filter(|parent| roots.iter().any(|root| parent.starts_with(root)));
    Ok(json!({"path":path,"parent":parent,"roots":roots,"entries":page,"nextCursor":next_cursor}))
}

fn canonical_roots(scope: &Scope) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for root in std::iter::once(&scope.cwd).chain(scope.roots.iter()) {
        if root.is_empty() {
            continue;
        }
        if let Ok(root) = dunce::canonicalize(root) {
            if root.is_dir() && !roots.contains(&root) {
                roots.push(root);
            }
        }
    }
    roots
}

fn opened_session_file(
    state: &AppState,
    scope: &Scope,
    session_id: &str,
    requested: &str,
    allow_grant: bool,
) -> Result<(PathBuf, File), String> {
    let requested = normalize_windows_path(requested);
    let requested_path = resolve_media_artifact_path(state, Path::new(&requested))
        .unwrap_or_else(|| Path::new(&requested).to_path_buf());
    let path = dunce::canonicalize(if requested_path.is_absolute() {
        requested_path
    } else {
        Path::new(&scope.cwd).join(requested_path)
    })
    .map_err(|error| format!("无法访问文件 {requested}: {error}"))?;
    if is_staging_file(&path) {
        return Err("incomplete transfers are not available".into());
    }
    // Validate and consume the same opened file. Every path component is opened
    // without following symlinks after canonicalization.
    let file = transfer::open_source_file(&path).map_err(|error| error.to_string())?;
    if !file
        .metadata()
        .map_err(|error| error.to_string())?
        .is_file()
    {
        return Err(format!("目标不是文件: {}", path.display()));
    }
    if canonical_roots(scope)
        .iter()
        .any(|root| path.starts_with(root))
    {
        return Ok((path, file));
    }
    // Persisted attachments authorize only their canonical file. Never grant
    // access to their parent directory, or follow a replaced attachment symlink
    // to a path which was not explicitly attached to this session.
    if state
        .store
        .session_has_attachment(session_id, &path.to_string_lossy())
        .map_err(|error| error.to_string())?
    {
        return Ok((path, file));
    }
    let artifact_authorized = state
        .store
        .list_artifacts(session_id)
        .map_err(|error| error.to_string())?
        .into_iter()
        .filter(|artifact| !artifact.path.is_empty())
        .any(|artifact| {
            let normalized = normalize_windows_path(&artifact.path);
            let artifact_path = Path::new(&normalized);
            let media_candidate = resolve_media_artifact_path(state, artifact_path);
            let workspace_candidate = (!artifact_path.is_absolute() && !scope.cwd.is_empty())
                .then(|| PathBuf::from(&scope.cwd).join(artifact_path));
            let artifact_path = [media_candidate.clone(), workspace_candidate.clone()]
                .into_iter()
                .flatten()
                .find(|candidate| candidate.is_file())
                .or(media_candidate)
                .or(workspace_candidate)
                .unwrap_or_else(|| artifact_path.to_path_buf());
            dunce::canonicalize(artifact_path)
                .map(|candidate| candidate == path)
                .unwrap_or(false)
        });
    if artifact_authorized {
        return Ok((path, file));
    }
    if allow_grant && access::allowed(state, session_id, &path, &file)? {
        return Ok((path, file));
    }
    Err(format!("拒绝打开当前会话未授权的文件: {}", path.display()))
}

/// Resolve media artifacts created before the stable runtime media root was
/// restored. The database may contain either `.miniq/media/<scope>/...` or an
/// absolute `<data-dir>/media/<scope>/...` path from the previous migration.
pub(crate) fn resolve_media_artifact_path(state: &AppState, path: &Path) -> Option<PathBuf> {
    resolve_media_artifact_entry_path(state, path, None)
}

pub(crate) fn resolve_media_artifact_entry_path(
    state: &AppState,
    path: &Path,
    title: Option<&str>,
) -> Option<PathBuf> {
    let normalized = path.to_string_lossy().replace('\\', "/");
    let relative = normalized
        .split_once("/.miniq/media/")
        .map(|(_, suffix)| PathBuf::from(suffix))
        .or_else(|| normalized.strip_prefix(".miniq/media/").map(PathBuf::from))
        .or_else(|| {
            let legacy_root = state.media_dir.parent()?.parent()?.parent()?.join("media");
            path.strip_prefix(legacy_root).ok().map(Path::to_path_buf)
        })?;
    let candidate = state.media_dir.join(relative);
    if candidate.is_file() {
        return Some(candidate);
    }
    let title = title?.trim();
    if title.is_empty() {
        return None;
    }
    let named = candidate.join(title);
    named.is_file().then_some(named)
}

pub(crate) fn normalize_windows_path(path: &str) -> String {
    if let Some(path) = path.strip_prefix("//?/UNC/") {
        return format!("\\\\{}", path.replace('/', "\\"));
    }
    if let Some(path) = path.strip_prefix("\\\\?\\UNC\\") {
        return format!("\\\\{path}");
    }
    if let Some(path) = path.strip_prefix("//?/") {
        return path.to_owned();
    }
    if let Some(path) = path.strip_prefix("\\\\?\\") {
        return path.to_owned();
    }
    path.to_owned()
}

fn is_staging_file(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name == ".partial")
        && path
            .parent()
            .and_then(Path::file_name)
            .and_then(|name| name.to_str())
            .is_some_and(|name| uuid::Uuid::parse_str(name).is_ok())
        && path
            .parent()
            .and_then(Path::parent)
            .and_then(Path::file_name)
            .is_some_and(|name| name == "inbox")
}

#[cfg(test)]
mod tests;
