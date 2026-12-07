//! Cross-session literal text search, one newest matching message per session.
use super::{row_mappers::row_to_message, MemoryError, Result, Store};
use miniq_protocol::{HistoryCursor, Message};
use rusqlite::params;
use serde::Serialize;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSearchMatch {
    #[serde(flatten)]
    pub message: Message,
    pub session_title: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSearchPage {
    pub matches: Vec<SessionSearchMatch>,
    pub next_cursor: Option<HistoryCursor>,
}

impl Store {
    pub fn search_messages(&self, query: &str, limit: usize) -> Result<Vec<Message>> {
        Ok(self
            .search_sessions_page(query, limit, None)?
            .matches
            .into_iter()
            .map(|hit| hit.message)
            .collect())
    }

    pub fn search_sessions_page(
        &self,
        query: &str,
        limit: usize,
        before: Option<&HistoryCursor>,
    ) -> Result<SessionSearchPage> {
        let query = query.trim();
        let size = i64::try_from(limit)
            .ok()
            .and_then(|limit| limit.checked_add(1))
            .ok_or_else(|| MemoryError::InvalidData("invalid search page size".into()))?;
        let mut page = SessionSearchPage {
            matches: Vec::new(),
            next_cursor: None,
        };
        if query.is_empty() || limit == 0 {
            return Ok(page);
        }
        let conn = self.conn.lock().unwrap();
        let mut statement = conn.prepare(
            "WITH ranked AS (
                SELECT id, session_id, created_at, ROW_NUMBER() OVER (
                    PARTITION BY session_id ORDER BY created_at DESC, id DESC
                ) AS position
                FROM messages
                WHERE role IN ('user', 'assistant') AND inherited = 0
                  AND instr(lower(content), lower(?1)) > 0
             )
             SELECT m.id, m.session_id, m.role, m.content, m.attachments_json,
                    m.created_at, m.steered, m.assistant_kind, m.reasoning,
                    m.pasted_text_json, s.title
             FROM ranked r JOIN messages m ON m.id = r.id
             JOIN sessions s ON s.id = r.session_id
             WHERE r.position = 1 AND (?2 IS NULL OR r.created_at < ?2
                 OR (r.created_at = ?2 AND r.id < ?3))
             ORDER BY m.created_at DESC, m.id DESC LIMIT ?4",
        )?;
        let rows = statement.query_map(
            params![query, before.map(|c| &c.at), before.map(|c| &c.id), size],
            |row| Ok((row_to_message(row)?, row.get::<_, String>(10)?)),
        )?;
        let mut rows = rows.collect::<std::result::Result<Vec<_>, _>>()?;
        if rows.len() > limit {
            // This lookahead row is returned by the following cursor page.
            rows.pop();
            page.next_cursor = rows.last().map(|(message, _)| HistoryCursor {
                at: message.created_at.clone(),
                id: message.id.clone(),
            });
        }
        let (mut messages, titles): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
        super::turn_timing::attach(&conn, &mut messages)?;
        page.matches = messages
            .into_iter()
            .zip(titles)
            .map(|(message, session_title)| SessionSearchMatch {
                message,
                session_title,
            })
            .collect();
        Ok(page)
    }
}

#[cfg(test)]
#[path = "session_search_tests.rs"]
mod tests;
