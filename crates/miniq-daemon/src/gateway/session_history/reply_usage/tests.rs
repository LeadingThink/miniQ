use super::*;
use serde_json::json;

fn call(protocol: &str, usage: Value) -> ModelCallRecord {
    serde_json::from_value(json!({
        "id":"call","sessionId":"session","turnId":"reply",
        "trace":{"purpose":"task","step":1,"attempt":1},
        "startedAt":"2026-09-09T00:00:00Z","status":"completed",
        "estimatedInputTokens":999,
        "request":{"apiProtocol":protocol,"model":"test"},
        "response":{"usage":usage}
    }))
    .unwrap()
}

#[test]
fn combines_all_turn_requests_without_double_counting_cache_or_reasoning() {
    let responses = call(
        "responses",
        json!({
            "input_tokens":100,"input_tokens_details":{"cached_tokens":80},
            "output_tokens":20,"output_tokens_details":{"reasoning_tokens":5},"total_tokens":120
        }),
    );
    let anthropic = call(
        "anthropic_messages",
        json!({
            "input_tokens":30,"cache_creation_input_tokens":10,"cache_read_input_tokens":60,"output_tokens":20
        }),
    );
    let mut retry = call(
        "chat_completions",
        json!({
            "prompt_tokens":8,"prompt_tokens_details":{"cached_tokens":0},"completion_tokens":2
        }),
    );
    retry.status = ModelCallStatus::Failed;
    let mut unrelated = responses.clone();
    unrelated.trace.purpose = ModelCallPurpose::SessionTitle;

    let usage = summarize(&[responses, anthropic, retry, unrelated]);
    assert_eq!(usage.total_tokens, Some(250));
    assert_eq!(usage.cached_input_tokens, Some(140));
    assert_eq!(usage.uncached_input_tokens, Some(68));
    assert_eq!(usage.output_tokens, Some(42));
}

#[test]
fn keeps_unreported_cache_unknown_and_retains_a_reported_zero() {
    let known = call(
        "chat_completions",
        json!({
            "prompt_tokens":0,"prompt_tokens_details":{"cached_tokens":0},"completion_tokens":0
        }),
    );
    assert_eq!(summarize(&[known.clone()]).cached_input_tokens, Some(0));
    let missing = call(
        "chat_completions",
        json!({"prompt_tokens":10,"completion_tokens":5}),
    );
    let usage = summarize(&[known, missing]);
    assert_eq!(usage.total_tokens, Some(15));
    assert_eq!(usage.output_tokens, Some(5));
    assert_eq!(usage.cached_input_tokens, None);
    assert_eq!(usage.uncached_input_tokens, None);
}
