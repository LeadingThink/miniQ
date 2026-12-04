use miniq_protocol::{HistoryCursor, ModelCallRecord, ModelCallsPage, ModelCallsParams};
use rusqlite::params;
use std::collections::BTreeMap;

use super::{MemoryError, Result, Store};

impl Store {
    pub fn save_model_call(&self, record: &ModelCallRecord) -> Result<()> {
        let raw = serde_json::to_string(record)?;
        let status = serde_json::to_value(record.status)?;
        let changed = self.conn.lock().unwrap().execute(
            "INSERT INTO model_calls (id, session_id, agent_id, started_at, status, record_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET status = excluded.status, record_json = excluded.record_json
             WHERE model_calls.session_id = excluded.session_id AND model_calls.agent_id IS excluded.agent_id",
            params![record.id, record.session_id, record.agent_id, record.started_at, status.as_str(), raw],
        )?;
        if changed == 0 {
            return Err(MemoryError::InvalidData(
                "model call belongs to a different session or agent".into(),
            ));
        }
        Ok(())
    }

    pub fn model_calls_page(&self, input: &ModelCallsParams) -> Result<ModelCallsPage> {
        if !(1..=100).contains(&input.limit) {
            return Err(MemoryError::InvalidData(
                "limit must be between 1 and 100".into(),
            ));
        }
        let conn = self.conn.lock().unwrap();
        let mut statement = conn.prepare(
            "SELECT record_json FROM model_calls
             WHERE session_id = ?1 AND (?2 IS NULL OR agent_id = ?2)
               AND (?3 IS NULL OR (started_at, id) < (?3, ?4))
             ORDER BY started_at DESC, id DESC LIMIT ?5",
        )?;
        let raw = statement.query_map(
            params![
                input.session_id,
                input.agent_id,
                input.before.as_ref().map(|cursor| &cursor.at),
                input.before.as_ref().map(|cursor| &cursor.id),
                input.limit + 1,
            ],
            |row| row.get::<_, String>(0),
        )?;
        let mut calls = raw
            .map(|row| Ok(serde_json::from_str::<ModelCallRecord>(&row?)?))
            .collect::<Result<Vec<_>>>()?;
        let next_cursor = if calls.len() > input.limit as usize {
            calls.pop();
            calls.last().map(|call| HistoryCursor {
                at: call.started_at.clone(),
                id: call.id.clone(),
            })
        } else {
            None
        };
        Ok(ModelCallsPage { calls, next_cursor })
    }

    /// Fetch main-conversation calls for the requested saved replies. A run starts
    /// with the reply ID, but an interim message can consume that ID. In that case
    /// recover the run from the latest task request in this reply's message span.
    pub fn reply_model_calls(
        &self,
        session_id: &str,
        reply_ids: &[String],
    ) -> Result<BTreeMap<String, Vec<ModelCallRecord>>> {
        let conn = self.conn.lock().unwrap();
        let mut statement = conn.prepare_cached(
            "WITH replies AS MATERIALIZED (
                 SELECT r.id, r.created_at, coalesce(
                     (SELECT r.id FROM model_calls c
                      WHERE c.session_id = ?1 AND c.agent_id IS NULL
                        AND json_extract(c.record_json, '$.turnId') = r.id LIMIT 1),
                     (SELECT json_extract(c.record_json, '$.turnId') FROM model_calls c
                      WHERE c.session_id = ?1 AND c.agent_id IS NULL
                        AND c.started_at <= r.created_at
                        AND c.started_at >= (SELECT m.created_at FROM messages m
                            WHERE m.session_id = ?1 AND (m.created_at, m.id) < (r.created_at, r.id)
                              AND ((m.role = 'user' AND m.steered = 0)
                                OR (m.role = 'assistant' AND m.assistant_kind IN ('final', 'interrupted')))
                            ORDER BY m.created_at DESC, m.id DESC LIMIT 1)
                        AND json_extract(c.record_json, '$.trace.purpose') = 'task'
                      ORDER BY c.started_at DESC, c.id DESC LIMIT 1)
                 ) AS run_id
                 FROM json_each(?2) ids JOIN messages r ON r.id = ids.value
                 WHERE r.session_id = ?1 AND r.role = 'assistant' AND r.inherited = 0
                   AND (r.assistant_kind IS NULL OR r.assistant_kind IN ('final', 'interrupted'))
             )
             SELECT r.id, c.record_json FROM replies r JOIN model_calls c
             ON c.session_id = ?1 AND c.agent_id IS NULL
               AND json_extract(c.record_json, '$.turnId') = r.run_id
               AND c.started_at <= r.created_at
             ORDER BY r.id, c.started_at, c.id",
        )?;
        let rows = statement.query_map(
            params![session_id, serde_json::to_string(reply_ids)?],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
        )?;
        let mut calls = BTreeMap::<_, Vec<_>>::new();
        for row in rows {
            let (reply_id, raw) = row?;
            calls
                .entry(reply_id)
                .or_default()
                .push(serde_json::from_str(&raw)?);
        }
        Ok(calls)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use miniq_protocol::ModelCallStatus;
    use serde_json::json;

    fn session(store: &Store, title: &str) -> String {
        let workspace = store
            .create_workspace(&format!("/tmp/model-calls-{title}"), title)
            .unwrap();
        store.create_session(&workspace.id, title).unwrap().id
    }

    fn record(id: &str, session_id: &str) -> ModelCallRecord {
        serde_json::from_value(json!({
            "id": id, "sessionId": session_id, "agentId": "child", "turnId": "turn",
            "trace": {"purpose":"task", "step":1, "attempt":1},
            "startedAt":"2026-09-09T00:00:00Z", "status":"running",
            "estimatedInputTokens":12,
            "response": {"usage":{"input_tokens":10}}
        }))
        .unwrap()
    }

    #[test]
    fn rejects_owner_changes_and_preserves_the_original_record() {
        let store = Store::open_in_memory().unwrap();
        let one = session(&store, "one");
        let two = session(&store, "two");
        let original = record("request", &one);
        assert_eq!(original.stream_ready_ms, None);
        assert_eq!(original.first_event_ms, None);
        assert_eq!(original.first_text_ms, None);
        store.save_model_call(&original).unwrap();
        let mut conflicting = original.clone();
        conflicting.session_id = two;
        assert!(store.save_model_call(&conflicting).is_err());
        conflicting.session_id = one.clone();
        conflicting.agent_id = None;
        assert!(store.save_model_call(&conflicting).is_err());
        let params: ModelCallsParams = serde_json::from_value(json!({"sessionId":one})).unwrap();
        let page = store.model_calls_page(&params).unwrap();
        assert_eq!(page.calls.len(), 1);
        assert_eq!(page.calls[0].agent_id, original.agent_id);
        conflicting.agent_id = original.agent_id;
        conflicting.status = ModelCallStatus::Completed;
        conflicting.stream_ready_ms = Some(20);
        conflicting.first_event_ms = Some(30);
        conflicting.first_text_ms = Some(40);
        store.save_model_call(&conflicting).unwrap();
        assert_eq!(
            store.model_calls_page(&params).unwrap().calls[0].status,
            ModelCallStatus::Completed
        );
        let updated = store.model_calls_page(&params).unwrap().calls.remove(0);
        assert_eq!(updated.stream_ready_ms, Some(20));
        assert_eq!(updated.first_event_ms, Some(30));
        assert_eq!(updated.first_text_ms, Some(40));
    }

    #[test]
    fn cursor_pages_equal_timestamps_without_losing_calls_or_crossing_sessions() {
        let store = Store::open_in_memory().unwrap();
        let one = session(&store, "one");
        let two = session(&store, "two");
        for id in ["a", "b", "c"] {
            store.save_model_call(&record(id, &one)).unwrap();
        }
        let other = record("other", &two);
        store.save_model_call(&other).unwrap();
        let mut params: ModelCallsParams =
            serde_json::from_value(json!({"sessionId":one, "limit":2})).unwrap();
        let first = store.model_calls_page(&params).unwrap();
        assert_eq!(
            first
                .calls
                .iter()
                .map(|call| call.id.as_str())
                .collect::<Vec<_>>(),
            ["c", "b"]
        );
        params.before = first.next_cursor;
        let second = store.model_calls_page(&params).unwrap();
        assert_eq!(second.calls[0].id, "a");
        assert!(second.next_cursor.is_none());
        params.before = None;
        params.agent_id = Some("absent-child".into());
        assert!(store.model_calls_page(&params).unwrap().calls.is_empty());
    }

    #[test]
    fn reply_usage_finds_runs_after_interim_and_steering_without_crossing_reply_boundaries() {
        use miniq_protocol::Role;
        let store = Store::open_in_memory().unwrap();
        let one = session(&store, "one");
        let two = session(&store, "two");
        for (id, role, kind, seconds) in [
            ("prompt", Role::User, None, 1),
            ("interim", Role::Assistant, Some("interim"), 3),
            ("steer", Role::User, None, 5),
            ("stopped", Role::Assistant, Some("interrupted"), 6),
            ("reply", Role::Assistant, Some("final"), 8),
            ("empty", Role::Assistant, Some("final"), 9),
        ] {
            store.append_message_with_id(id, &one, role, id).unwrap();
            store
                .conn
                .lock()
                .unwrap()
                .execute(
                    "UPDATE messages SET created_at=?2, assistant_kind=?3, steered=?4 WHERE id=?1",
                    params![
                        id,
                        format!("2026-09-09T00:00:{seconds:02}Z"),
                        kind,
                        id == "steer"
                    ],
                )
                .unwrap();
        }
        for (id, session, turn, agent, seconds) in [
            ("first", &one, "interim", None, 2),
            ("retry", &one, "interim", None, 4),
            ("child", &one, "interim", Some("agent"), 4),
            ("other", &two, "interim", None, 4),
            ("second", &one, "reply", None, 7),
        ] {
            let mut call = record(id, session);
            call.agent_id = agent.map(str::to_owned);
            call.turn_id = turn.into();
            call.started_at = format!("2026-09-09T00:00:{seconds:02}Z");
            store.save_model_call(&call).unwrap();
        }
        let ids = ["interim", "stopped", "reply", "empty"].map(str::to_owned);
        let calls = store.reply_model_calls(&one, &ids).unwrap();
        assert_eq!(calls.keys().collect::<Vec<_>>(), &["reply", "stopped"]);
        assert_eq!(
            calls["stopped"]
                .iter()
                .map(|call| call.id.as_str())
                .collect::<Vec<_>>(),
            ["first", "retry"]
        );
        assert_eq!(calls["reply"][0].id, "second");
        assert!(store.reply_model_calls(&two, &ids).unwrap().is_empty());
    }
}
