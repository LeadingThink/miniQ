use super::ToolError;
use miniq_protocol::share::{valid_id, SHARE_API, SHARE_VIEW};
use serde::Deserialize;
use serde_json::{json, Value};
use std::fmt::Write;

pub(super) struct ShareRequest {
    id: String,
    page: u32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SharePage {
    id: String,
    published: bool,
    title: String,
    messages: Vec<SharedMessage>,
    message_count: u32,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    next_page: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SharedMessage {
    role: String,
    content: String,
    created_at: String,
}

impl ShareRequest {
    pub(super) fn parse(url: &url::Url, page: u32) -> Result<Option<Self>, ToolError> {
        let view = url::Url::parse(SHARE_VIEW).unwrap();
        if url.origin() != view.origin() || url.path() != view.path() {
            return Ok(None);
        }
        let mut ids = url.query_pairs().filter(|(key, _)| key == "share");
        let Some((_, id)) = ids.next() else {
            return Ok(None);
        };
        if !valid_id(&id) || ids.next().is_some() {
            return Err(ToolError::InvalidInput("分享链接无效".into()));
        }
        Ok(Some(Self {
            id: id.into_owned(),
            page,
        }))
    }

    pub(super) fn url(&self) -> String {
        format!("{SHARE_API}/{}?page={}", self.id, self.page)
    }

    pub(super) fn decode(&self, body: &[u8]) -> Result<Value, ToolError> {
        let invalid = || ToolError::ExecutionFailed("分享内容格式无效".into());
        let page: SharePage = serde_json::from_slice(body).map_err(|_| invalid())?;
        if page.id != self.id
            || !page.published
            || page.messages.is_empty()
            || page.message_count < page.messages.len() as u32
            || (self.page == 0
                && page.next_page.is_none()
                && page.message_count != page.messages.len() as u32)
            || page.next_page.is_some_and(|next| {
                self.page.checked_add(1) != Some(next) || next >= page.message_count
            })
        {
            return Err(invalid());
        }
        let mut content = format!("{}\n", page.title);
        for message in page.messages {
            if !matches!(message.role.as_str(), "user" | "assistant") {
                return Err(invalid());
            }
            writeln!(
                content,
                "\n[{} {}]\n{}",
                message.created_at, message.role, message.content
            )
            .unwrap();
        }
        Ok(
            json!({"content":content,"page":self.page,"nextPage":page.next_page,"messageCount":page.message_count}),
        )
    }
}
