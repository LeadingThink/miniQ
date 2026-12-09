use std::time::{Duration, SystemTime};

use serde_json::Value;

use crate::provider::{indicates_context_window_overflow, ProviderError};

impl ProviderError {
    pub(crate) async fn from_http_response(response: reqwest::Response) -> Self {
        let status = response.status().as_u16();
        let retry_after = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| parse_retry_after(value, SystemTime::now()));
        if status == 413 {
            return Self::RequestTooLarge {
                bytes: None,
                limit: None,
            };
        }
        match response.text().await {
            Ok(body) => Self::from_api_response(status, body, retry_after),
            Err(error) => Self::Api {
                status,
                body: format!("could not read provider error response: {error}"),
                retry_after,
            },
        }
    }

    pub(crate) fn from_api_response(
        status: u16,
        body: String,
        retry_after: Option<Duration>,
    ) -> Self {
        if status == 413 {
            Self::RequestTooLarge {
                bytes: None,
                limit: None,
            }
        } else if indicates_context_window_overflow(&body) {
            Self::ContextWindowExceeded
        } else {
            Self::Api {
                status,
                body,
                retry_after,
            }
        }
    }

    pub(crate) fn from_stream_error(prefix: &str, error: &Value) -> Self {
        let serialized = error.to_string();
        if indicates_request_too_large(&serialized) {
            return Self::RequestTooLarge {
                bytes: None,
                limit: None,
            };
        }
        let detail = error
            .get("message")
            .and_then(Value::as_str)
            .or_else(|| error.as_str())
            .map(str::to_owned)
            .unwrap_or_else(|| error.to_string());
        let message = format!("{prefix}: {detail}");
        if indicates_context_window_overflow(&serialized) {
            Self::ContextWindowExceeded
        } else if is_permanent_stream_error(error, &detail)
            || (requires_user_action(error) && !is_transient_file_download_timeout(prefix, error))
        {
            Self::InvalidResponse(message)
        } else {
            // The request already passed upstream validation (HTTP 200 was
            // returned and the stream started), so a mid-stream failure is
            // almost always the upstream or network, not the request itself.
            // Default to retryable and only fail fast on known permanent
            // classes above. The caller bounds attempts using its retry budget.
            Self::Transient(message)
        }
    }

    pub fn is_retryable(&self) -> bool {
        match self {
            Self::Http(error) => {
                error.is_timeout()
                    || error.is_connect()
                    || error.is_request()
                    || error.is_body()
                    || error.is_decode()
            }
            Self::Api { status, body, .. } => {
                let error = serde_json::from_str::<Value>(body)
                    .unwrap_or_else(|_| Value::String(body.clone()));
                !requires_user_action(error.get("error").unwrap_or(&error))
                    && matches!(status, 408 | 429 | 500 | 502 | 503 | 504 | 529)
            }
            Self::Transient(_)
            | Self::EmptyResponse
            | Self::IncompleteStream
            | Self::OutputLimitReached(_)
            | Self::IncompleteToolArguments { .. } => true,
            Self::Refusal
            | Self::InvalidResponse(_)
            | Self::ContextWindowExceeded
            | Self::RequestTooLarge { .. }
            | Self::Attachment { .. }
            | Self::Config(_) => false,
        }
    }

    pub fn retry_after(&self) -> Option<Duration> {
        match self {
            Self::Api { retry_after, .. } => *retry_after,
            _ => None,
        }
    }

    /// OneAPI may wrap an upstream route failure as a generic 404. It is safe
    /// to try another protocol only when the body identifies that wrapper;
    /// ordinary missing-model and invalid-request 404s remain permanent.
    pub(crate) fn is_protocol_route_not_found(&self) -> bool {
        let Self::Api { status, body, .. } = self else {
            return false;
        };
        if *status != 404 {
            return false;
        }
        let Ok(payload) = serde_json::from_str::<Value>(body) else {
            return false;
        };
        let Some(error) = payload.get("error") else {
            return false;
        };
        error.get("message").and_then(Value::as_str) == Some("openai_error")
            && ["type", "code"].iter().any(|field| {
                error.get(field).and_then(Value::as_str) == Some("bad_response_status_code")
            })
    }
}

fn parse_retry_after(value: &str, now: SystemTime) -> Option<Duration> {
    let value = value.trim();
    if let Ok(seconds) = value.parse::<u64>() {
        return Some(Duration::from_secs(seconds));
    }
    httpdate::parse_http_date(value)
        .ok()
        .map(|date| date.duration_since(now).unwrap_or_default())
}

fn requires_user_action(error: &Value) -> bool {
    let detail = error.to_string().to_ascii_lowercase();
    [
        "insufficient_quota",
        "billing_not_active",
        "credit_balance_too_low",
        "usage_limit_reached",
        "insufficient quota",
        "exceeded your current quota",
        "credit balance",
        "billing hard limit",
        "authentication_error",
        "invalid_api_key",
        "permission_error",
        "permission_denied",
        "unauthenticated",
        "invalid_request_error",
        "invalid_argument",
        "not_found_error",
        "model_not_found",
    ]
    .iter()
    .any(|value| detail.contains(value))
}

/// Match provider codes exactly. An outage in a content-filter service can
/// mention the filter in its message without actually rejecting the request.
fn is_permanent_stream_error(error: &Value, message: &str) -> bool {
    if ["code", "type", "status"]
        .iter()
        .filter_map(|field| error.get(field)?.as_str())
        .any(|field| {
            matches!(
                field.to_ascii_lowercase().as_str(),
                "content_filter"
                    | "content_policy_violation"
                    | "image_content_policy_violation"
                    | "refusal"
                    | "invalid_prompt"
                    | "image_file_not_found"
                    | "not_found"
                    | "billing_error"
            )
        })
    {
        return true;
    }
    let message = message.trim().to_ascii_lowercase();
    matches!(
        message.as_str(),
        "content_filter"
            | "content-filter"
            | "refusal"
            | "content filtered"
            | "response incomplete: content_filter"
    ) || message.starts_with("refusal:")
}

fn indicates_request_too_large(detail: &str) -> bool {
    let detail = detail.to_ascii_lowercase();
    detail.contains("request_too_large")
        || detail.contains("request too large")
        || detail.contains("body_too_large")
        || detail.contains("body too large")
}

/// Anthropic can report a remote attachment download timeout as an
/// `invalid_request_error`. The request is valid and succeeds when the
/// provider retries the file fetch, so keep this narrow case in the retry
/// budget without making ordinary invalid requests retryable.
fn is_transient_file_download_timeout(prefix: &str, error: &Value) -> bool {
    if prefix != "Anthropic Messages API error" {
        return false;
    }
    let detail = error
        .get("message")
        .and_then(Value::as_str)
        .or_else(|| error.as_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    detail.contains("timed out while trying to download the file")
}

#[cfg(test)]
mod tests;
