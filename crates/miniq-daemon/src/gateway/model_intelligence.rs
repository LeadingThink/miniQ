use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

use miniq_protocol::{ErrorCode, RpcError};
use serde::Deserialize;
use serde_json::{json, Value};

const ENDPOINT: &str = "https://oneapi.zaiwenai.com/v1/models/details";
const PAGE_SIZE: usize = 48;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const TOTAL_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Deserialize)]
struct Response {
    code: String,
    data: Page,
}

#[derive(Deserialize)]
struct Page {
    total: u64,
    models: Vec<Row>,
}

#[derive(Deserialize)]
struct Row {
    model_id: String,
    #[serde(default)]
    aa_intelligence_index: Value,
    aa_index_version: Option<String>,
    aa_index_id: Option<String>,
    aa_intelligence_desc: Option<String>,
    aa_updated_at: Option<f64>,
}

pub(super) async fn intelligence(raw: Option<Value>) -> Result<Value, RpcError> {
    if raw.as_ref().is_some_and(|value| {
        !value.is_null() && !value.as_object().is_some_and(|object| object.is_empty())
    }) {
        return Err(RpcError::new(
            ErrorCode::InvalidParams,
            "model.intelligence takes no parameters",
        ));
    }
    intelligence_for(ENDPOINT).await
}

// Endpoint injection is private and used only by HTTP fixtures; RPC callers cannot set it.
async fn intelligence_for(endpoint: &str) -> Result<Value, RpcError> {
    tokio::time::timeout(TOTAL_TIMEOUT, read_pages(endpoint))
        .await
        .map_err(|_| error("model intelligence pagination timed out"))?
}

async fn read_pages(endpoint: &str) -> Result<Value, RpcError> {
    // A dedicated public-data client must never inherit provider auth or cookies.
    let client = reqwest::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(http_error)?;
    let mut total = None;
    let mut seen = HashSet::new();
    let mut models = BTreeMap::new();
    for page in 1_u64.. {
        let response = client
            .get(endpoint)
            .query(&[
                ("page", page.to_string()),
                ("page_size", PAGE_SIZE.to_string()),
                ("keyword", String::new()),
                ("provider", String::new()),
                ("model_type", "chat".into()),
                ("sort_by", "name".into()),
                ("sort_order", "asc".into()),
            ])
            .send()
            .await
            .map_err(http_error)?;
        if !response.status().is_success() {
            return Err(error(format!(
                "model intelligence returned HTTP {}",
                response.status().as_u16()
            )));
        }
        let payload: Response = response.json().await.map_err(http_error)?;
        if payload.code != "0" {
            return Err(error("model intelligence endpoint rejected the request"));
        }
        let data = payload.data;
        if total.is_some_and(|expected| expected != data.total) {
            return Err(error("model intelligence total changed during pagination"));
        }
        total = Some(data.total);
        if data.models.len() > PAGE_SIZE {
            return Err(error("model intelligence page exceeds page_size"));
        }
        if data.models.is_empty() && (seen.len() as u64) < data.total {
            return Err(error(
                "model intelligence returned an incomplete empty page",
            ));
        }
        for row in data.models {
            if row.model_id.trim().is_empty() || !seen.insert(row.model_id.clone()) {
                return Err(error(
                    "model intelligence returned an empty or duplicate model_id",
                ));
            }
            if let Some(score) = row.aa_intelligence_index.as_f64() {
                if score.is_finite() && score >= 0.0 {
                    models.insert(
                        row.model_id,
                        json!({
                            "score": score,
                            "version": row.aa_index_version,
                            "indexId": row.aa_index_id,
                            "description": row.aa_intelligence_desc,
                            "updatedAt": row.aa_updated_at,
                        }),
                    );
                }
            }
        }
        if (seen.len() as u64) > data.total {
            return Err(error("model intelligence rows exceed total"));
        }
        if seen.len() as u64 == data.total {
            return Ok(json!({"models": models}));
        }
    }
    Err(error("model intelligence page number overflow"))
}

fn error(message: impl Into<String>) -> RpcError {
    RpcError::new(ErrorCode::ProviderError, message)
}

fn http_error(_: reqwest::Error) -> RpcError {
    error("could not read model intelligence; invalid response or connection failure")
}

#[cfg(test)]
mod tests;
