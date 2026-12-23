//! Narrow agent projection. Never include reasoning, attachments, tool outputs or environment.
use super::{memory_policy, MemoryError, Result, Store};
use miniq_protocol::{ConversationHistoryParams, HistoryCursor};
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};

impl Store {
    pub fn conversation_history(
        &self,
        current: &str,
        input: &ConversationHistoryParams,
    ) -> Result<Value> {
        let conn = self.conn.lock().unwrap();
        if !memory_policy::settings(&conn)?.recall_enabled
            || !memory_policy::session_enabled(&conn, current)?
        {
            return Err(MemoryError::InvalidData(
                "当前会话未启用记忆或已关闭记忆引用，无法读取其他会话".into(),
            ));
        }
        if !(1..=100).contains(&input.limit) {
            return Err(MemoryError::InvalidData("invalid history page size".into()));
        }
        // A guessed ID must pass the same checks as a title search, under the same lock.
        let scope = format!(
            "FROM sessions s WHERE s.id != ?1 AND s.archived=0
            AND s.workspace_id=(SELECT workspace_id FROM sessions WHERE id=?1)
            AND {}",
            memory_policy::SESSION_ENABLED
        );
        if let Some(id) = &input.source_session_id {
            let title: String = conn
                .query_row(
                    &format!("SELECT s.title {scope} AND s.id=?2"),
                    params![current, id],
                    |row| row.get(0),
                )
                .optional()?
                .ok_or_else(|| MemoryError::InvalidData("此会话不在可读取范围内".into()))?;
            let (records, next) = transcript(&conn, id, input)?;
            return Ok(json!({"sessionId":id,"title":title,"records":records,"nextCursor":next}));
        }
        let mut statement = conn.prepare(&format!(
            "SELECT s.id,s.updated_at,s.title {scope}
            AND (?2='' OR instr(lower(s.title),lower(?2)) > 0)
            AND (?3 IS NULL OR (s.updated_at,s.id) < (?3,?4))
            ORDER BY s.updated_at DESC,s.id DESC LIMIT ?5"
        ))?;
        let rows = statement.query(params![
            current,
            input.query.trim(),
            input.before.as_ref().map(|c| &c.at),
            input.before.as_ref().map(|c| &c.id),
            input.limit + 1
        ])?;
        let (sessions, next) = page(rows, input.limit, |row, cursor| {
            Ok(json!({"sessionId":cursor.id,"updatedAt":cursor.at,"title":row.get::<_,String>(2)?}))
        })?;
        Ok(json!({"sessions":sessions,"nextCursor":next}))
    }
}

fn transcript(
    conn: &Connection,
    id: &str,
    input: &ConversationHistoryParams,
) -> Result<(Vec<Value>, Option<HistoryCursor>)> {
    // Search only fields the caller may see. In particular a match must not reveal
    // whether a secret occurred in a tool's output or environment.
    let mut statement = conn.prepare(
        "WITH records AS (
            SELECT id,created_at,role,content,NULL AS status FROM messages
            WHERE session_id=?1 AND inherited=0 AND role IN ('user','assistant')
            UNION ALL
            SELECT id,created_at,tool_name,
                CASE tool_name WHEN 'shell_run' THEN json_extract(input_json,'$.command')
                               ELSE json_extract(input_json,'$.commands') END,status
            FROM tool_calls WHERE ?2 AND session_id=?1
              AND ((tool_name='shell_run' AND json_type(input_json,'$.command')='text')
                OR (tool_name='shell_batch' AND json_type(input_json,'$.commands')='array'
                    AND NOT EXISTS (SELECT 1 FROM json_each(input_json,'$.commands') WHERE type!='text')))
        ) SELECT id,created_at,role,content,status FROM records
          WHERE (?3 IS NULL OR (created_at,id) < (?3,?4))
            AND (?5='' OR instr(lower(content),lower(?5)) > 0)
          ORDER BY created_at DESC,id DESC LIMIT ?6",
    )?;
    let rows = statement.query(params![
        id,
        input.include_commands,
        input.before.as_ref().map(|c| &c.at),
        input.before.as_ref().map(|c| &c.id),
        input.query.trim(),
        input.limit + 1
    ])?;
    let (mut records, next) = page(rows, input.limit, |row, cursor| {
        let role: String = row.get(2)?;
        let content: String = row.get(3)?;
        let mut record = json!({"id":cursor.id,"createdAt":cursor.at,"role":role});
        match role.as_str() {
            "shell_run" | "shell_batch" => {
                record["status"] = json!(row.get::<_, String>(4)?);
                if role == "shell_batch" {
                    record["commands"] = json!(serde_json::from_str::<Vec<String>>(&content)?);
                } else {
                    record["command"] = Value::String(content);
                }
            }
            _ => record["content"] = Value::String(content),
        }
        Ok(record)
    })?;
    records.reverse();
    Ok((records, next))
}

fn page(
    mut rows: rusqlite::Rows<'_>,
    limit: u32,
    project: impl Fn(&rusqlite::Row<'_>, &HistoryCursor) -> Result<Value>,
) -> Result<(Vec<Value>, Option<HistoryCursor>)> {
    let mut values = Vec::new();
    let mut cursor = None;
    while let Some(row) = rows.next()? {
        if values.len() == limit as usize {
            return Ok((values, cursor));
        }
        let current = HistoryCursor {
            id: row.get(0)?,
            at: row.get(1)?,
        };
        values.push(project(row, &current)?);
        cursor = Some(current);
    }
    Ok((values, None))
}
