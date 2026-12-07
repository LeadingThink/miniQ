use crate::{preview::PreviewKind, rpc::SessionSummary};
use serde_json::Value;

/// UI-independent state for the native Win7 window.
#[derive(Default)]
pub struct ChatViewModel {
    pub sessions: Vec<SessionSummary>,
    pub active_session: Option<String>,
    pub working_directory: Option<String>,
    pub messages: Vec<Value>,
    pub preview: Option<(String, PreviewKind)>,
    pub error: Option<String>,
}

impl ChatViewModel {
    pub fn directory_text(&self, loading: bool) -> &str {
        if self.active_session.is_none() {
            "请新建或选择会话"
        } else if loading {
            "正在读取工作目录…"
        } else {
            self.working_directory
                .as_deref()
                .filter(|path| !path.is_empty())
                .unwrap_or("未获取到工作目录")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_status_never_shows_a_stale_path_without_an_open_session() {
        let mut model = ChatViewModel::default();
        assert_eq!(model.directory_text(false), "请新建或选择会话");
        model.working_directory = Some("C:\\previous".into());
        assert_eq!(model.directory_text(true), "请新建或选择会话");
        model.active_session = Some("new".into());
        assert_eq!(model.directory_text(true), "正在读取工作目录…");
        model.working_directory = None;
        assert_eq!(model.directory_text(false), "未获取到工作目录");
        model.working_directory = Some(String::new());
        assert_eq!(model.directory_text(false), "未获取到工作目录");
    }

    #[test]
    fn directory_preserves_the_complete_unicode_path_and_spaces() {
        let path = format!("C:\\用户\\{}\\项目🦀 ", "很长的目录\\".repeat(80));
        let model = ChatViewModel {
            active_session: Some("a".into()),
            working_directory: Some(path.clone()),
            ..Default::default()
        };
        assert_eq!(model.directory_text(false), path);
    }
}
