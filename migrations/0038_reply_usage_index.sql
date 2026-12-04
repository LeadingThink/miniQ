CREATE INDEX idx_model_calls_reply_turn
ON model_calls(session_id, json_extract(record_json, '$.turnId'), started_at)
WHERE agent_id IS NULL;
