use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

#[cfg(windows)]
mod native;
#[cfg(windows)]
pub use native::{choose_directory, open_prepared, prepare_path, Prepared};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewKind {
    Text,
    Image,
    Pdf,
    Unsupported,
}

impl Default for PreviewKind {
    fn default() -> Self {
        Self::Unsupported
    }
}

pub fn kind(path: &Path) -> PreviewKind {
    match path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "txt" | "md" | "json" | "toml" | "yaml" | "yml" | "rs" | "ts" | "tsx" | "js" | "css"
        | "html" | "htm" => PreviewKind::Text,
        "png" | "jpg" | "jpeg" | "gif" | "bmp" => PreviewKind::Image,
        "pdf" => PreviewKind::Pdf,
        _ => PreviewKind::Unsupported,
    }
}

pub fn read_text(path: &Path, max_bytes: usize) -> Result<String, String> {
    let file = File::open(path).map_err(|error| error.to_string())?;
    let metadata = file.metadata().map_err(|error| error.to_string())?;
    if !metadata.is_file() {
        return Err("只能预览普通文件".into());
    }
    let limit = u64::try_from(max_bytes)
        .ok()
        .and_then(|value| value.checked_add(1))
        .ok_or("文本读取上限无效")?;
    if metadata.len() >= limit {
        return Err("文件过大，无法在 Win7 预览窗口中打开".into());
    }
    // The extra byte detects growth after metadata without reading an unbounded file.
    let mut bytes = Vec::new();
    file.take(limit)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() > max_bytes {
        return Err("文件过大，无法在 Win7 预览窗口中打开".into());
    }
    String::from_utf8(bytes).map_err(|_| "文件不是 UTF-8 文本".into())
}

pub fn image_path(path: &Path) -> Result<PathBuf, String> {
    if kind(path) != PreviewKind::Image {
        return Err("不是受支持的图片文件".into());
    }
    if !path.is_file() {
        return Err("文件不存在".into());
    }
    Ok(path.to_path_buf())
}
