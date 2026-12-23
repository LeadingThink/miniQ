//! web_fetch: fetch a page as readable text. High risk (network access),
//! goes through per-domain approval in the executor. Search lives in
//! `web_search.rs`.

use async_trait::async_trait;
use miniq_protocol::RiskLevel;
use miniq_sandbox::Risk;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::router::{parse_input, Tool, ToolContext, ToolError};
mod share;
use share::ShareRequest;

const FETCH_DEFAULT_MAX_BYTES: usize = 2 * 1024 * 1024;
const FETCH_TIMEOUT_SECS: u64 = 30;

fn network_risk(reason: String) -> Risk {
    Risk {
        level: RiskLevel::High,
        reason,
    }
}

/// Extract the host from a URL input field for risk display and approval
/// pattern scoping.
pub fn url_host(input: &Value) -> Option<String> {
    let raw = input.get("url")?.as_str()?;
    let parsed = url::Url::parse(raw).ok()?;
    parsed.host_str().map(|h| h.to_string())
}

fn validate_url(raw: &str) -> Result<url::Url, ToolError> {
    let parsed =
        url::Url::parse(raw).map_err(|e| ToolError::InvalidInput(format!("bad url: {e}")))?;
    if parsed.scheme() != "http" && parsed.scheme() != "https" {
        return Err(ToolError::InvalidInput(format!(
            "unsupported scheme: {}",
            parsed.scheme()
        )));
    }
    Ok(parsed)
}

// ---- web_fetch ----

pub struct WebFetchTool;

#[derive(Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct WebFetchInput {
    /// HTTP(S) URL to fetch.
    url: String,
    /// Response size cap in bytes (default 2 MiB).
    #[serde(default)]
    max_bytes: Option<usize>,
    /// Question or extraction goal for the fetched content.
    #[serde(default)]
    prompt: Option<String>,
    /// For miniQ shares, pass nextPage here until it is null.
    #[serde(default)]
    share_page: u32,
}

#[async_trait]
impl Tool for WebFetchTool {
    fn name(&self) -> &str {
        "web_fetch"
    }
    fn description(&self) -> &str {
        "Fetch a web page and return its readable text content (HTML is converted to \
         plain text). For miniQ share links, reads published conversation text directly, \
         one page at a time. Requires approval per domain."
    }
    fn parameters_schema(&self) -> Value {
        serde_json::to_value(schemars::schema_for!(WebFetchInput)).unwrap()
    }
    fn evaluate_risk(&self, _ctx: &ToolContext, input: &Value) -> Risk {
        match url_host(input) {
            Some(host) => network_risk(format!("network access to {host}")),
            None => Risk {
                level: RiskLevel::Blocked,
                reason: "missing or invalid url".into(),
            },
        }
    }
    async fn execute(&self, _ctx: &ToolContext, input: Value) -> Result<Value, ToolError> {
        let p: WebFetchInput = parse_input(input)?;
        let parsed = validate_url(&p.url)?;
        let share = ShareRequest::parse(&parsed, p.share_page)?;
        if share.is_none() && p.share_page != 0 {
            return Err(ToolError::InvalidInput(
                "sharePage 仅适用于 miniQ 分享链接".into(),
            ));
        }

        let mut builder = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(FETCH_TIMEOUT_SECS))
            .user_agent("miniQ/0.1 (+local desktop agent)");
        let target = if let Some(share) = &share {
            builder = builder.redirect(reqwest::redirect::Policy::none());
            share.url()
        } else {
            parsed.into()
        };
        let client = builder
            .build()
            .map_err(|e| ToolError::ExecutionFailed(e.to_string()))?;
        let response = client
            .get(target)
            .send()
            .await
            .map_err(|e| ToolError::ExecutionFailed(format!("fetch failed: {e}")))?;

        fetch_content(response, &p, share).await
    }
}

async fn fetch_content(
    response: reqwest::Response,
    p: &WebFetchInput,
    share: Option<ShareRequest>,
) -> Result<Value, ToolError> {
    let max_bytes = p.max_bytes.unwrap_or(FETCH_DEFAULT_MAX_BYTES);
    let status = response.status().as_u16();
    if share.is_some() && !response.status().is_success() {
        return Err(ToolError::ExecutionFailed(match status {
            404 => "此分享不存在、已撤销或已到期".into(),
            _ => format!("分享读取失败（HTTP {status}）"),
        }));
    }
    let final_url = response.url().to_string();
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();

    // Stream the body with a hard size cap.
    let mut body: Vec<u8> = Vec::new();
    let mut truncated = false;
    let mut stream = response.bytes_stream();
    use futures_util::StreamExt;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| ToolError::ExecutionFailed(e.to_string()))?;
        if body.len() + chunk.len() > max_bytes {
            if share.is_some() {
                return Err(ToolError::ExecutionFailed(
                    "分享页超过大小限制，请增大 maxBytes 后重试".into(),
                ));
            }
            body.extend_from_slice(&chunk[..max_bytes - body.len()]);
            truncated = true;
            break;
        }
        body.extend_from_slice(&chunk);
    }

    let mut result = if let Some(share) = share {
        share.decode(&body)?
    } else {
        json!({"content":readable_text(&body,&content_type)?})
    };
    result["url"] = json!(p.url);
    result["finalUrl"] = json!(final_url);
    result["status"] = json!(status);
    result["contentType"] = json!(content_type);
    result["truncated"] = json!(truncated);
    result["prompt"] = json!(p.prompt);
    Ok(result)
}

fn readable_text(body: &[u8], content_type: &str) -> Result<String, ToolError> {
    if content_type.contains("text/html") {
        Ok(html2text::from_read(body, 100))
    } else if content_type.contains("text/")
        || content_type.contains("json")
        || content_type.contains("xml")
        || content_type.is_empty()
    {
        Ok(String::from_utf8_lossy(body).into_owned())
    } else {
        Err(ToolError::ExecutionFailed(format!(
            "unsupported content type: {content_type}"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::get;

    async fn serve(app: axum::Router) -> u16 {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        port
    }

    fn ctx() -> ToolContext {
        ToolContext::new(std::path::PathBuf::from("."))
    }

    #[tokio::test]
    async fn fetch_html_to_text() {
        let app = axum::Router::new().route(
            "/page",
            get(|| async {
                axum::response::Html(
                    "<html><head><script>evil()</script></head>\
                     <body><h1>Title</h1><p>Hello <b>world</b></p></body></html>",
                )
            }),
        );
        let port = serve(app).await;
        let out = WebFetchTool
            .execute(
                &ctx(),
                json!({"url": format!("http://127.0.0.1:{port}/page")}),
            )
            .await
            .unwrap();
        assert_eq!(out["status"], 200);
        let content = out["content"].as_str().unwrap();
        assert!(content.contains("Title"));
        assert!(content.contains("Hello"));
        assert!(!content.contains("evil"), "script content must be stripped");
    }

    #[tokio::test]
    async fn fetch_size_cap() {
        let app = axum::Router::new().route("/big", get(|| async { "x".repeat(10_000) }));
        let port = serve(app).await;
        let out = WebFetchTool
            .execute(
                &ctx(),
                json!({"url": format!("http://127.0.0.1:{port}/big"), "maxBytes": 1000}),
            )
            .await
            .unwrap();
        assert_eq!(out["truncated"], true);
        assert_eq!(out["content"].as_str().unwrap().len(), 1000);
    }

    #[tokio::test]
    async fn fetch_rejects_bad_scheme_and_reports_domain_risk() {
        let err = WebFetchTool
            .execute(&ctx(), json!({"url": "file:///etc/passwd"}))
            .await
            .unwrap_err();
        assert!(err.to_string().contains("unsupported scheme"));

        let risk = WebFetchTool.evaluate_risk(&ctx(), &json!({"url": "https://example.com/x"}));
        assert_eq!(risk.level, RiskLevel::High);
        assert!(risk.reason.contains("example.com"));
    }
}

#[cfg(test)]
#[path = "web/share_tests.rs"]
mod share_tests;
