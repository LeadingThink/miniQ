use serde::Deserialize;
use std::{fs, path::PathBuf};

#[derive(Debug, Deserialize)]
pub struct UpdateManifest { pub version: String, pub url: String, pub sha256: String, pub notes: Option<String> }

pub fn manifest_url() -> String {
    std::env::var("MINIQ_WIN7_UPDATE_MANIFEST")
        .unwrap_or_else(|_| "https://oss.zaiwen.top/releases/miniq-win7/latest.json".into())
}

pub fn staged_path(version: &str) -> PathBuf {
    std::env::temp_dir().join(format!("miniq-win7-update-{version}.exe"))
}

pub fn verify_sha256(path: &std::path::Path, expected: &str) -> Result<(), String> {
    use std::io::Read;
    use sha2::{Digest, Sha256};
    let mut file = fs::File::open(path).map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(|error| error.to_string())?;
    if expected.len() != 64 || !expected.bytes().all(|byte| byte.is_ascii_hexdigit()) { return Err("更新包校验值格式无效".into()); }
    if bytes.is_empty() { return Err("更新包为空".into()); }
    let actual = format!("{:x}", Sha256::digest(bytes));
    if !actual.eq_ignore_ascii_case(expected) { return Err("更新包 SHA-256 校验失败".into()); }
    Ok(())
}

pub fn launch_installer(path: &std::path::Path) -> Result<(), String> {
    if !path.is_file() { return Err("更新安装包不存在".into()); }
    std::process::Command::new(path).arg("/SILENT").spawn().map(|_| ()).map_err(|error| error.to_string())
}