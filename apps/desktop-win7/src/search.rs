//! Paginated cross-session search state, independent of Win32 controls.
use crate::rpc::RpcClient;
use serde::{Deserialize, Serialize};
use serde_json::json;

pub const PAGE_SIZE: usize = 50;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cursor {
    pub at: String,
    pub id: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub id: String,
    pub session_id: String,
    pub session_title: String,
    pub role: String,
    pub content: String,
    pub created_at: String,
}
impl Hit {
    pub fn label(&self) -> String {
        format!(
            "{} · {} · {}",
            self.session_title,
            self.role_label(),
            self.created_at
        )
        .replace('\0', "\\0")
    }
    fn role_label(&self) -> &str {
        match self.role.as_str() {
            "user" => "你",
            "assistant" => "助手",
            _ => &self.role,
        }
    }
    pub fn detail(&self) -> String {
        format!(
            "会话：{}\n会话 ID：{}\n{} · {}\n\n{}",
            self.session_title,
            self.session_id,
            self.role_label(),
            self.created_at,
            self.content
        )
        .replace('\0', "\\0")
        .replace("\r\n", "\n")
        .replace('\n', "\r\n")
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub matches: Vec<Hit>,
    pub next_cursor: Option<Cursor>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub generation: u64,
    pub query: String,
    pub before: Option<Cursor>,
}
impl Request {
    pub async fn execute(&self, client: &RpcClient) -> Result<Page, String> {
        client
            .call(
                "session.search",
                json!({
                    "query":self.query,"limit":PAGE_SIZE,"before":self.before
                }),
            )
            .await
    }
}

#[derive(Default)]
pub struct Search {
    generation: u64,
    pub query: String,
    pub hits: Vec<Hit>,
    pub next: Option<Cursor>,
    pub pending: Option<Request>,
    pub error: Option<String>,
}
impl Search {
    pub fn clear(&mut self) {
        self.generation += 1;
        self.query.clear();
        self.hits.clear();
        self.next = None;
        self.pending = None;
        self.error = None;
    }
    pub fn begin(&mut self, query: &str, more: bool) -> Option<Request> {
        let query = query.trim();
        let before = if more {
            if self.pending.is_some() || query != self.query {
                return None;
            }
            Some(self.next.clone()?)
        } else {
            self.clear();
            if query.is_empty() {
                return None;
            }
            self.query = query.into();
            None
        };
        self.generation += 1;
        let request = Request {
            generation: self.generation,
            query: query.into(),
            before,
        };
        self.error = None;
        self.pending = Some(request.clone());
        Some(request)
    }
    pub fn finish(&mut self, request: &Request, result: Result<Page, String>) -> bool {
        if self.pending.as_ref() != Some(request) {
            return false;
        }
        self.pending = None;
        match result {
            Ok(page) if page.next_cursor.is_some() && page.next_cursor == request.before => {
                self.error = Some("搜索分页游标未前进，请重新搜索".into());
            }
            Ok(page) => {
                self.next = page.next_cursor;
                for hit in page.matches {
                    if !self.hits.iter().any(|old| old.session_id == hit.session_id) {
                        self.hits.push(hit);
                    }
                }
            }
            Err(error) => self.error = Some(error),
        }
        true
    }
}

#[cfg(test)]
#[path = "search_tests.rs"]
mod tests;
