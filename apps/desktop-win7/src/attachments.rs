//! Local attachments: no upload, execution, or automatic source-file cleanup.
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, path::PathBuf};

#[cfg(windows)]
pub mod clipboard;
pub mod formats;
#[cfg(windows)]
mod image;
pub mod lifecycle;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Attachment {
    pub path: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<String>,
}

#[derive(Debug)]
pub struct DraftItem {
    pub id: u64,
    pub attachment: Attachment,
    owned: Option<lifecycle::OwnedFile>,
}

#[derive(Default)]
pub struct Drafts {
    next: u64,
    sessions: HashMap<String, Vec<DraftItem>>,
}

impl Drafts {
    pub fn items(&self, session: &str) -> &[DraftItem] {
        self.sessions.get(session).map(Vec::as_slice).unwrap_or(&[])
    }
    pub fn add(&mut self, session: String, attachments: Vec<Attachment>) {
        let items = self.sessions.entry(session).or_default();
        for attachment in attachments {
            self.next += 1;
            items.push(DraftItem {
                id: self.next,
                attachment,
                owned: None,
            });
        }
    }
    pub fn add_prepared(&mut self, session: String, mut batch: lifecycle::Prepared) {
        for attachment in batch.attachments.drain(..) {
            let owned = batch
                .owned
                .iter()
                .position(|file| file.path == PathBuf::from(&attachment.path))
                .map(|index| batch.owned.remove(index));
            self.add(session.clone(), vec![attachment]);
            self.sessions
                .get_mut(&session)
                .unwrap()
                .last_mut()
                .unwrap()
                .owned = owned;
        }
    }
    /// Once dispatched, a timeout/disconnect cannot prove that daemon did not receive it.
    pub fn submitted(&mut self, session: &str, ids: &[u64]) {
        if let Some(items) = self.sessions.get_mut(session) {
            for item in items.iter_mut().filter(|item| ids.contains(&item.id)) {
                if let Some(file) = &mut item.owned {
                    file.keep = true;
                }
            }
        }
    }
    pub fn acknowledged(&mut self, session: &str, ids: &[u64], message: &serde_json::Value) {
        let persisted = from_message(message);
        if let Some(items) = self.sessions.get_mut(session) {
            for (index, id) in ids.iter().enumerate() {
                if let Some(item) = items.iter_mut().find(|item| item.id == *id) {
                    if let Some(file) = &mut item.owned {
                        // Positional, complete daemon receipt only; missing/same source retains it.
                        file.keep = !(persisted.len() == ids.len()
                            && persisted.get(index).is_some_and(|a| {
                                !a.path.is_empty()
                                    && PathBuf::from(&a.path).is_absolute()
                                    && PathBuf::from(&a.path) != file.path
                            }));
                    }
                }
            }
        }
        self.remove(session, ids);
    }
    pub fn remove(&mut self, session: &str, ids: &[u64]) {
        if let Some(items) = self.sessions.get_mut(session) {
            items.retain(|item| !ids.contains(&item.id));
        }
    }
    pub fn snapshot(&self, session: &str) -> (Vec<u64>, Vec<String>) {
        self.items(session)
            .iter()
            .map(|item| (item.id, item.attachment.path.clone()))
            .unzip()
    }
}

/// Worker-only: reject the entire batch if any path is invalid. No lossy paths.
pub fn validate_files(paths: Vec<PathBuf>) -> Result<Vec<Attachment>, String> {
    if paths.is_empty() {
        return Err("没有文件".into());
    }
    paths
        .into_iter()
        .map(|path| {
            if !path.is_absolute()
                || !path
                    .metadata()
                    .map_err(|e| format!("{}: {e}", path.display()))?
                    .is_file()
            {
                return Err(format!(
                    "附件必须是可访问的绝对文件路径：{}",
                    path.display()
                ));
            }
            let name = path
                .file_name()
                .and_then(|v| v.to_str())
                .ok_or("文件名不是有效 Unicode")?
                .to_owned();
            let _readable =
                std::fs::File::open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            let path = path.to_str().ok_or("文件路径不是有效 Unicode")?.to_owned();
            if path.contains('\0') {
                return Err("文件路径包含 NUL".into());
            }
            Ok(Attachment {
                path,
                name,
                mime_type: None,
            })
        })
        .collect()
}

pub fn from_message(message: &serde_json::Value) -> Vec<Attachment> {
    message
        .get("attachments")
        .and_then(|value| serde_json::from_value(value.clone()).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn attachment_snapshot_receipt_preserves_additions_and_other_sessions() {
        let a = Attachment {
            path: "C:/中文.txt".into(),
            name: "中文.txt".into(),
            mime_type: None,
        };
        let mut drafts = Drafts::default();
        drafts.add("a".into(), vec![a.clone()]);
        let (ids, paths) = drafts.snapshot("a");
        assert_eq!(paths, [a.path.clone()]);
        drafts.add("a".into(), vec![a.clone()]);
        drafts.add("b".into(), vec![a]);
        // Failure means no acknowledgement/removal; queued and message share removal.
        assert_eq!(drafts.items("a").len(), 2);
        drafts.remove("a", &ids);
        drafts.remove("a", &ids);
        assert_eq!(drafts.items("a").len(), 1);
        assert_eq!(drafts.items("b").len(), 1);
    }
    #[test]
    fn attachment_batch_is_all_or_nothing_and_does_not_delete_sources() {
        let dir = std::env::temp_dir().join(format!("miniq-attachments-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("中文.txt");
        std::fs::write(&file, "完整正文").unwrap();
        assert!(validate_files(vec![file.clone(), dir.clone()]).is_err());
        assert!(validate_files(vec![file.clone(), dir.join("missing")]).is_err());
        assert_eq!(
            validate_files(vec![file.clone(), file.clone()])
                .unwrap()
                .len(),
            2
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "完整正文");
        let mut long = dir.clone();
        for _ in 0..8 {
            long = long.join("中文长路径目录abcdefgh");
        }
        std::fs::create_dir_all(&long).unwrap();
        let long_file = long.join("完整文件.txt");
        std::fs::write(&long_file, "long path").unwrap();
        assert!(long_file.as_os_str().len() > 260);
        let attachments = validate_files(vec![file.clone(), long_file.clone()]).unwrap();
        assert_eq!(attachments[1].path, long_file.to_str().unwrap());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
