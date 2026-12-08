//! Structured conversation cards and canonical plain-text transcript formatting.

use super::markdown::{self, Block};
use crate::attachments::{self, Attachment};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageRole {
    User,
    Assistant,
    System,
    Developer,
    Tool,
    Other,
}

impl MessageRole {
    pub fn from_raw(raw: &str) -> Self {
        match raw {
            "user" => Self::User,
            "assistant" => Self::Assistant,
            "system" => Self::System,
            "developer" => Self::Developer,
            "tool" => Self::Tool,
            _ => Self::Other,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::User => "你",
            Self::Assistant => "miniQ 助手",
            Self::System => "系统",
            Self::Developer => "开发者",
            Self::Tool => "工具",
            Self::Other => "消息",
        }
    }

    pub const fn plain_label(self) -> &'static str {
        match self {
            Self::User => "你 · 已开始",
            Self::Assistant => "助手",
            Self::System => "系统",
            Self::Developer => "开发者",
            Self::Tool => "工具",
            Self::Other => "消息",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MessageKind {
    History,
    Streaming,
    Queued { position: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageCard {
    pub id: String,
    pub role: MessageRole,
    pub role_label: String,
    pub kind: MessageKind,
    pub raw_text: String,
    pub blocks: Vec<Block>,
    pub attachments: Vec<Attachment>,
}

pub fn message_is_empty(content: &str, attachments: &[Attachment]) -> bool {
    content.trim().is_empty() && attachments.is_empty()
}

pub fn build_cards(messages: &[Value], streaming: &str, queue: &[Value]) -> Vec<MessageCard> {
    let mut cards = Vec::new();
    for (index, message) in messages.iter().enumerate() {
        let content = message["content"].as_str().unwrap_or("");
        let attached = attachments::from_message(message);
        if message_is_empty(content, &attached) {
            continue;
        }
        let role = MessageRole::from_raw(message["role"].as_str().unwrap_or(""));
        let id = message["id"]
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| format!("msg-{index}"));
        let visible = markdown::visible_text(content);
        let blocks = if visible.trim().is_empty() {
            Vec::new()
        } else {
            markdown::parse(&visible)
        };
        cards.push(MessageCard {
            id,
            role,
            role_label: role.label().to_owned(),
            kind: MessageKind::History,
            raw_text: visible,
            blocks,
            attachments: attached,
        });
    }

    if !streaming.is_empty() {
        let visible = markdown::visible_text(streaming);
        cards.push(MessageCard {
            id: "streaming".into(),
            role: MessageRole::Assistant,
            role_label: "miniQ 助手 · 生成中".into(),
            kind: MessageKind::Streaming,
            blocks: markdown::parse(&visible),
            raw_text: visible,
            attachments: Vec::new(),
        });
    }

    for (index, item) in queue.iter().enumerate() {
        let content = item["content"].as_str().unwrap_or("");
        let attached = attachments::from_message(item);
        if message_is_empty(content, &attached) {
            continue;
        }
        let position = item["position"]
            .as_u64()
            .map(|n| n.to_string())
            .or_else(|| item["position"].as_str().map(str::to_owned))
            .unwrap_or_else(|| (index + 1).to_string());
        let visible = markdown::visible_text(content);
        cards.push(MessageCard {
            id: format!("queued-{index}"),
            role: MessageRole::User,
            role_label: format!("排队等待 · #{position}"),
            kind: MessageKind::Queued { position },
            blocks: if visible.trim().is_empty() {
                Vec::new()
            } else {
                markdown::parse(&visible)
            },
            raw_text: visible,
            attachments: attached,
        });
    }

    cards
}

/// Canonical plain-text transcript used for full-conversation clipboard copy and diagnostics.
pub fn format_plain_transcript(messages: &[Value], streaming: &str, queue: &[Value]) -> String {
    let mut text = String::new();
    let lines = |s: &str| s.replace("\r\n", "\n").replace('\n', "\r\n");

    for message in messages {
        let content = message["content"].as_str().unwrap_or("");
        let attached = attachments::from_message(message);
        if message_is_empty(content, &attached) {
            continue;
        }
        let role = MessageRole::from_raw(message["role"].as_str().unwrap_or("")).plain_label();
        text.push_str(&format!("【{role}】\r\n"));
        if !content.trim().is_empty() {
            text.push_str(&format!("{}\r\n", lines(content)));
        }
        append_attachments(&mut text, &attached);
        text.push_str("\r\n");
    }

    if !streaming.is_empty() {
        text.push_str(&format!("【助手 · 生成中】\r\n{}", lines(streaming)));
    }

    for item in queue {
        let content = item["content"].as_str().unwrap_or("");
        let attached = attachments::from_message(item);
        if message_is_empty(content, &attached) {
            continue;
        }
        text.push_str(&format!(
            "\r\n【排队等待 · {}】\r\n{}\r\n",
            item["position"],
            lines(content)
        ));
        append_attachments(&mut text, &attached);
    }

    if text.is_empty() {
        text = WELCOME_TEXT.into();
    }
    markdown::visible_text(&text)
}

fn append_attachments(text: &mut String, attached: &[Attachment]) {
    for attachment in attached {
        text.push_str(&format!(
            "附件：{}\r\n{}\r\n",
            attachment.name, attachment.path
        ));
    }
}

pub const WELCOME_TEXT: &str = "欢迎使用 miniQ\r\n\r\n你的本地智能助手，让想法在这里开始。\r\n\r\n1. 点击左下角“模型设置”，连接本地或在线模型服务。\r\n2. 点击左上角“新建会话”并选择项目目录，或从左侧选择已有会话。\r\n3. 在下方输入问题，或直接粘贴图片/文件，点击“发送”或按 Ctrl+Enter 提交。\r\n\r\n提示：本地模型服务可不填写 API 密钥。";

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn omits_empty_messages_and_keeps_attachment_only_cards() {
        let messages = vec![
            json!({"id":"empty","role":"assistant","content":" \r\n "}),
            json!({
                "id":"img",
                "role":"user",
                "content":"",
                "attachments":[{"name":"shot.png","path":"C:/shot.png"}]
            }),
            json!({"id":"ans","role":"assistant","content":"安装已开始。"}),
        ];
        let cards = build_cards(&messages, "", &[]);
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].id, "img");
        assert_eq!(cards[0].attachments.len(), 1);
        assert_eq!(cards[1].id, "ans");
        assert_eq!(cards[1].raw_text, "安装已开始。");

        let plain = format_plain_transcript(&messages[2..], "", &[]);
        assert_eq!(plain, "【助手】\r\n安装已开始。\r\n\r\n");
    }

    #[test]
    fn builds_streaming_and_queued_cards_preserving_nul() {
        let queue = vec![json!({"position":1,"content":"后续\0任务"})];
        let cards = build_cards(&[], "```sh\necho hi", &queue);
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].kind, MessageKind::Streaming);
        assert_eq!(
            cards[1].kind,
            MessageKind::Queued {
                position: "1".into()
            }
        );
        assert_eq!(cards[1].raw_text, "后续\\0任务");
    }
}
