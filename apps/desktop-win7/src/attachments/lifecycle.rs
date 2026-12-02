use super::Attachment;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
};

/// Only privately generated files enter this type. User paths never do.
#[derive(Debug)]
pub struct OwnedFile {
    pub path: PathBuf,
    pub keep: bool,
}
impl OwnedFile {
    pub fn new(path: PathBuf) -> Self {
        Self { path, keep: false }
    }
}
impl Drop for OwnedFile {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}
#[derive(Default)]
pub struct Prepared {
    pub attachments: Vec<Attachment>,
    pub owned: Vec<OwnedFile>,
}
impl From<Vec<Attachment>> for Prepared {
    fn from(attachments: Vec<Attachment>) -> Self {
        Self {
            attachments,
            owned: vec![],
        }
    }
}

#[derive(Clone, Default)]
pub struct Pending(Arc<Mutex<HashMap<String, usize>>>);
pub struct Ticket {
    pending: Pending,
    session: String,
}
impl Pending {
    pub fn begin(&self, session: &str) -> Ticket {
        *self.0.lock().unwrap().entry(session.into()).or_default() += 1;
        Ticket {
            pending: self.clone(),
            session: session.into(),
        }
    }
    pub fn busy(&self, session: &str) -> bool {
        self.0.lock().unwrap().get(session).copied().unwrap_or(0) != 0
    }
}
impl Drop for Ticket {
    fn drop(&mut self) {
        let mut counts = self.pending.0.lock().unwrap();
        if let Some(count) = counts.get_mut(&self.session) {
            *count -= 1;
            if *count == 0 {
                counts.remove(&self.session);
            }
        }
    }
}

#[derive(Default)]
pub struct CopyState {
    generation: u64,
}
#[derive(Clone, Copy)]
pub struct CopyTicket {
    generation: u64,
    sequence: u32,
}
impl CopyState {
    pub fn begin(&mut self, sequence: u32) -> CopyTicket {
        self.generation += 1;
        CopyTicket {
            generation: self.generation,
            sequence,
        }
    }
    pub fn current(&self, ticket: CopyTicket, sequence: u32) -> bool {
        ticket.generation == self.generation && ticket.sequence == sequence
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::attachments::Drafts;
    use serde_json::json;
    #[test]
    fn pending_counts_queued_and_worker_tickets_per_session() {
        let pending = Pending::default();
        let queued = pending.begin("a");
        let worker = pending.begin("a");
        let other = pending.begin("b");
        drop(queued);
        assert!(pending.busy("a"));
        drop(worker);
        assert!(!pending.busy("a"));
        assert!(pending.busy("b"));
        drop(other);
        assert!(!pending.busy("b"));
    }
    #[test]
    fn copy_requires_unchanged_sequence_and_latest_generation() {
        let mut state = CopyState::default();
        let first = state.begin(7);
        assert!(state.current(first, 7));
        assert!(!state.current(first, 8));
        let latest = state.begin(7);
        assert!(!state.current(first, 7));
        assert!(state.current(latest, 7));
        assert!(!state.current(latest, 0));
    }
    fn prepared(path: &std::path::Path) -> Prepared {
        std::fs::write(path, b"owned").unwrap();
        Prepared {
            attachments: vec![Attachment {
                path: path.to_str().unwrap().into(),
                name: "paste.png".into(),
                mime_type: None,
            }],
            owned: vec![OwnedFile::new(path.into())],
        }
    }
    #[test]
    fn generated_files_cleanup_remove_receiver_drop_and_receipt_policy() {
        let dir = std::env::temp_dir().join(format!("miniq-owned-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("paste.png");
        let (tx, rx) = std::sync::mpsc::channel();
        drop(rx);
        drop(tx.send(prepared(&path)));
        assert!(!path.exists());
        let mut drafts = Drafts::default();
        drafts.add_prepared("a".into(), prepared(&path));
        let (ids, _) = drafts.snapshot("a");
        drafts.remove("a", &ids);
        assert!(!path.exists());
        for mode in ["timeout", "same", "missing", "persisted"] {
            drafts.add_prepared("a".into(), prepared(&path));
            let (ids, _) = drafts.snapshot("a");
            drafts.submitted("a", &ids);
            match mode {
                "timeout" => drafts.remove("a", &ids),
                "same" => drafts.acknowledged(
                    "a",
                    &ids,
                    &json!({"attachments":[{"path":path,"name":"paste.png"}]}),
                ),
                "missing" => drafts.acknowledged("a", &ids, &json!({})),
                _ => drafts.acknowledged(
                    "a",
                    &ids,
                    &json!({"attachments":[{"path":dir.join("daemon.png"),"name":"paste.png"}]}),
                ),
            }
            assert_eq!(path.exists(), mode != "persisted", "{mode}");
        }
        let source = dir.join("user.png");
        std::fs::write(&source, "user").unwrap();
        drafts.add(
            "a".into(),
            vec![Attachment {
                path: source.to_str().unwrap().into(),
                name: "user.png".into(),
                mime_type: None,
            }],
        );
        let (ids, _) = drafts.snapshot("a");
        drafts.remove("a", &ids);
        assert!(source.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
