use super::*;
use serde_json::json;

#[test]
fn transient_statuses_and_permanent_errors_are_distinguished() {
    for status in [408, 429, 500, 502, 503, 504, 529] {
        assert!(
            ProviderError::from_api_response(status, "temporary failure".into(), None)
                .is_retryable()
        );
    }
    for status in [400, 401, 403, 404, 422, 501] {
        assert!(
            !ProviderError::from_api_response(status, "invalid request".into(), None)
                .is_retryable()
        );
    }
    for error in [
        json!({"code":"insufficient_quota"}),
        json!({"type":"billing_not_active"}),
        json!({"message":"Your credit balance is too low"}),
        json!({"type":"invalid_request_error","message":"model temporarily unavailable for this request"}),
        json!({"status":"INVALID_ARGUMENT"}),
    ] {
        for status in [429, 500, 503] {
            assert!(!ProviderError::from_api_response(
                status,
                json!({"error":error}).to_string(),
                None
            )
            .is_retryable());
        }
    }
}

#[test]
fn request_too_large_is_a_safe_non_retryable_error_for_http_413() {
    let error = ProviderError::from_api_response(
        413,
        r#"{"error":{"message":"secret prompt", "api_key":"sk-secret"},"audio":"secret-audio"}"#
            .into(),
        Some(Duration::from_secs(1)),
    );
    assert!(matches!(
        error,
        ProviderError::RequestTooLarge {
            bytes: None,
            limit: None
        }
    ));
    assert!(!error.is_retryable());
    let message = error.to_string();
    assert!(message.contains("request too large"));
    assert!(!message.contains("secret prompt"));
    assert!(!message.contains("sk-secret"));
    assert!(!message.contains("secret-audio"));
    assert_eq!(error.retry_after(), None);
}

#[test]
fn request_too_large_sse_errors_are_safe_and_non_retryable() {
    for error in [
        json!({"code":"request_too_large","message":"secret prompt"}),
        json!({"type":"body too large","message":"sk-secret"}),
        json!("request body too large: secret-audio"),
    ] {
        let classified = ProviderError::from_stream_error("provider error", &error);
        assert!(matches!(
            classified,
            ProviderError::RequestTooLarge {
                bytes: None,
                limit: None
            }
        ));
        assert!(!classified.is_retryable());
        let message = classified.to_string();
        assert!(!message.contains("secret"));
        assert!(!message.contains("sk-secret"));
        assert!(!message.contains("secret-audio"));
    }
}

#[test]
fn only_oneapi_route_wrapper_404_is_protocol_fallback_eligible() {
    let route_failure = ProviderError::from_api_response(
        404,
        json!({
            "error": {
                "message": "openai_error",
                "type": "bad_response_status_code",
                "code": "bad_response_status_code"
            }
        })
        .to_string(),
        None,
    );
    assert!(route_failure.is_protocol_route_not_found());

    for body in [
        json!({"error":{"code":"model_not_found"}}).to_string(),
        json!({"error":{"code":"not_found_error","message":"model not found"}}).to_string(),
        "not found".to_string(),
    ] {
        assert!(!ProviderError::from_api_response(404, body, None).is_protocol_route_not_found());
    }
}

#[test]
fn stream_errors_preserve_codes_even_when_the_message_is_only_busy() {
    for error in [
        json!({"type":"overloaded_error","message":"busy"}),
        json!({"code":"server_is_overloaded"}),
        json!({"status":"UNAVAILABLE"}),
        json!({"message":"Our servers are currently overloaded. Please try again later."}),
    ] {
        assert!(ProviderError::from_stream_error("test", &error).is_retryable());
    }
    for error in [
        json!({"code":"invalid_api_key"}),
        json!({"type":"invalid_request_error","message":"invalid tools"}),
        json!({"type":"invalid_request_error","message":"overloaded model is not enabled"}),
        json!({"code":"insufficient_quota","message":"overloaded"}),
    ] {
        assert!(!ProviderError::from_stream_error("test", &error).is_retryable());
    }
}

#[test]
fn unknown_midstream_errors_default_to_retryable() {
    // https://github.com/LeadingThink/miniQ/issues/79 — HTTP 200 was already
    // returned and the stream started, so an unrecognized mid-stream failure
    // is almost always the upstream or network, not the request itself.
    for error in [
        json!({"message": "openai_error"}),
        json!({"message": "openai_error", "type": "bad_response_status_code", "code": "bad_response_status_code"}),
        json!({"type": "api_error", "message": "Internal server error"}),
        json!({"type": "server_error", "message": "busy"}),
        json!({"type": "server_error", "message": "content_filter service unavailable"}),
        json!({"message": "524 timeout"}),
        json!({"message": "503 Service Unavailable"}),
        json!({}),
        json!("something broke mid-stream"),
    ] {
        let classified = ProviderError::from_stream_error("provider stream error", &error);
        assert!(
            matches!(classified, ProviderError::Transient(_)),
            "{error} should default to transient, got {classified:?}"
        );
        assert!(classified.is_retryable());
    }
}

#[test]
fn known_permanent_midstream_errors_still_fail_fast() {
    for error in [
        json!({"code": "model_not_found", "message": "The model does not exist"}),
        json!({"type": "not_found_error", "message": "model not found"}),
        json!({"code": "insufficient_quota"}),
        json!({"type": "authentication_error", "message": "invalid api key"}),
        json!({"type": "invalid_request_error", "message": "invalid tools"}),
        json!({"message": "response incomplete: content_filter"}),
        json!({"message": "refusal: blocked by safety system"}),
        json!({"code": "image_content_policy_violation"}),
        json!({"code": "invalid_prompt"}),
        json!({"code": "image_file_not_found"}),
        json!({"status": "NOT_FOUND"}),
        json!({"type": "billing_error"}),
    ] {
        let classified = ProviderError::from_stream_error("provider stream error", &error);
        assert!(
            matches!(classified, ProviderError::InvalidResponse(_)),
            "{error} should stay permanent, got {classified:?}"
        );
        assert!(!classified.is_retryable());
    }
}

#[test]
fn stream_read_failures_are_retryable() {
    for error in [
        json!({"type":"stream_read_error"}),
        json!({"code":"stream_read_error"}),
        json!({"message":"Responses API error: stream_read_error"}),
        json!("stream read error"),
        json!({"message":"upstream closed with premature EOF"}),
    ] {
        assert!(ProviderError::from_stream_error("test", &error).is_retryable());
    }
}

#[test]
fn anthropic_file_download_timeouts_are_retryable_even_when_marked_invalid_request() {
    let error = json!({
        "type": "invalid_request_error",
        "message": "The request timed out while trying to download the file."
    });
    let classified = ProviderError::from_stream_error("Anthropic Messages API error", &error);
    assert!(
        classified.is_retryable(),
        "Anthropic's file download timeout should recover on a later request: {classified:?}"
    );
    assert!(matches!(classified, ProviderError::Transient(_)));

    let other_provider = ProviderError::from_stream_error("Responses API error", &error);
    assert!(!other_provider.is_retryable());

    // Other invalid-request errors still require user action and must not enter
    // the automatic model retry loop.
    let invalid = json!({
        "type": "invalid_request_error",
        "message": "The requested model does not support this input"
    });
    assert!(!ProviderError::from_stream_error("test", &invalid).is_retryable());
}

#[test]
fn interrupted_upstream_streams_are_retryable() {
    for error in [
        json!({"message":"Upstream response stream was interrupted"}),
        json!("Upstream response stream was interrupted"),
        json!({"message":"upstream stream interrupted"}),
        json!({"message":"Upstream HTTP/2 stream failed"}),
        json!("Upstream HTTP/2 stream failed"),
        json!({"message":"Connection reset by peer"}),
        json!({"message":"upstream connect error or disconnect/reset before headers"}),
        json!({"message":"502 Bad Gateway"}),
        json!({"message":"504 Gateway Timeout"}),
    ] {
        let classified = ProviderError::from_stream_error("Responses API error", &error);
        assert!(
            matches!(classified, ProviderError::Transient(_)),
            "{error} should be transient, got {classified:?}"
        );
        assert!(classified.is_retryable());
    }
    // Invalid requests stay permanent even if the gateway text mentions an interruption.
    let invalid = json!({
        "type": "invalid_request_error",
        "message": "stream was interrupted because the tools are invalid"
    });
    assert!(!ProviderError::from_stream_error("test", &invalid).is_retryable());
    let invalid = json!({
        "type": "invalid_request_error",
        "message": "Upstream HTTP/2 stream failed"
    });
    assert!(!ProviderError::from_stream_error("test", &invalid).is_retryable());
}

#[test]
fn retry_after_supports_delta_seconds_and_http_dates_without_shortening_long_hints() {
    let now = httpdate::parse_http_date("Wed, 21 Oct 2015 07:28:00 GMT").unwrap();
    assert_eq!(
        parse_retry_after("600", now),
        Some(Duration::from_secs(600))
    );
    assert_eq!(
        parse_retry_after("Wed, 21 Oct 2015 07:28:09 GMT", now),
        Some(Duration::from_secs(9))
    );
    assert_eq!(
        parse_retry_after("Wed, 21 Oct 2015 07:27:00 GMT", now),
        Some(Duration::ZERO)
    );
    for invalid in ["NaN", "-2", "invalid", ""] {
        assert_eq!(parse_retry_after(invalid, now), None);
    }
}

#[tokio::test]
async fn connection_closed_before_response_headers_is_retryable() {
    use tokio::io::AsyncReadExt;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = [0_u8; 1024];
        assert!(socket.read(&mut request).await.unwrap() > 0);
        // Drop an established connection without sending any response headers.
    });
    let error = reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(2))
        .build()
        .unwrap()
        .get(format!("http://{address}"))
        .send()
        .await
        .unwrap_err();
    server.await.unwrap();
    assert!(error.is_request());
    assert!(!error.is_connect() && !error.is_body() && !error.is_timeout());
    assert!(ProviderError::Http(error).is_retryable());

    let invalid = reqwest::Client::new()
        .get("invalid URL")
        .send()
        .await
        .unwrap_err();
    assert!(!ProviderError::Http(invalid).is_retryable());
}

#[tokio::test]
async fn response_body_decode_failures_are_retryable() {
    use axum::{routing::get, Router};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        axum::serve(
            listener,
            Router::new().route(
                "/",
                get(|| async { ([("content-type", "application/json")], "{\"result\":") }),
            ),
        )
        .await
        .unwrap();
    });
    let response = reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .get(format!("http://{address}/"))
        .send()
        .await
        .unwrap();
    let error = response.json::<Value>().await.unwrap_err();
    assert!(error.is_decode());
    assert!(!error.is_body() && !error.is_request() && !error.is_timeout());
    assert!(ProviderError::Http(error).is_retryable());
    server.abort();
}

#[tokio::test]
async fn every_wire_protocol_preserves_http_retry_metadata() {
    use crate::{
        AnthropicProvider, ChatMessage, CompletionRequest, ModelProvider, OpenAiCompatProvider,
        ProviderConfig, ResponsesProvider,
    };
    use axum::{
        http::{header::RETRY_AFTER, StatusCode},
        routing::post,
        Json, Router,
    };
    let router = Router::new().fallback(post(|| async {
        (
            StatusCode::TOO_MANY_REQUESTS,
            [(RETRY_AFTER, "9")],
            Json(json!({"error":{"code":"rate_limit_exceeded"}})),
        )
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let config = ProviderConfig {
        base_url: format!("http://{}", listener.local_addr().unwrap()),
        api_key: "test-only".into(),
        model: "test".into(),
        api_protocol: Default::default(),
        reasoning_effort: None,
    };
    let server = tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    let providers: Vec<Box<dyn ModelProvider>> = vec![
        Box::new(OpenAiCompatProvider::new(config.clone())),
        Box::new(ResponsesProvider::new(config.clone())),
        Box::new(AnthropicProvider::new(config)),
    ];
    for provider in providers {
        let response = provider
            .stream_complete(CompletionRequest {
                context_compact_threshold: None,
                trace: Default::default(),
                messages: vec![ChatMessage::user("test")],
                tools: vec![],
                temperature: None,
                max_output_tokens: None,
            })
            .await;
        let error = match response {
            Err(error) => error,
            Ok(_) => panic!("expected a rate limit"),
        };
        assert!(error.is_retryable());
        assert_eq!(error.retry_after(), Some(Duration::from_secs(9)));
    }
    server.abort();
}
