use super::*;
use axum::{extract::Request, routing::get, Router};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

struct Fixture {
    endpoint: String,
    requests: Arc<Mutex<Vec<Captured>>>,
    server: tokio::task::JoinHandle<()>,
}

struct Captured {
    uri: String,
    headers: axum::http::HeaderMap,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.server.abort();
    }
}

async fn fixture(responses: Vec<(u16, String)>) -> Fixture {
    let responses = Arc::new(Mutex::new(VecDeque::from(responses)));
    let requests = Arc::new(Mutex::new(Vec::new()));
    let captured = requests.clone();
    let app = Router::new().route(
        "/v1/models/details",
        get(move |request: Request| {
            let responses = responses.clone();
            let captured = captured.clone();
            async move {
                captured.lock().unwrap().push(Captured {
                    uri: request.uri().to_string(),
                    headers: request.headers().clone(),
                });
                let (status, body) = responses.lock().unwrap().pop_front().unwrap();
                (
                    axum::http::StatusCode::from_u16(status).unwrap(),
                    [("content-type", "application/json")],
                    body,
                )
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    Fixture {
        endpoint: format!("http://{address}/v1/models/details"),
        requests,
        server: tokio::spawn(async move { axum::serve(listener, app).await.unwrap() }),
    }
}

fn page(total: Value, rows: Vec<Value>) -> (u16, String) {
    (
        200,
        json!({"code":"0", "data":{"total":total,"models":rows}}).to_string(),
    )
}

fn row(id: &str, score: Value) -> Value {
    json!({"model_id":id,"aa_intelligence_index":score})
}

#[tokio::test]
async fn intelligence_reads_every_page_with_fixed_query_and_no_credentials() {
    let first = (0..48)
        .map(|i| row(&format!("vendor/model-{i}"), json!(i)))
        .collect();
    let fixture = fixture(vec![
        page(json!(50), first),
        page(
            json!(50),
            vec![row("org/nested/model", json!(23.5)), row("last", json!(7))],
        ),
    ])
    .await;
    let result = intelligence_for(&fixture.endpoint).await.unwrap();
    assert_eq!(result["models"].as_object().unwrap().len(), 50);
    assert_eq!(
        result["models"]["vendor/model-0"],
        json!({"score":0.0,"version":null,"description":null,"indexId":null,"updatedAt":null})
    );
    assert_eq!(result["models"]["org/nested/model"]["score"], 23.5);
    let requests = fixture.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    for (index, request) in requests.iter().enumerate() {
        let url = url::Url::parse(&format!("http://fixture{}", request.uri)).unwrap();
        let query = url.query_pairs().into_owned().collect::<BTreeMap<_, _>>();
        assert_eq!(
            query,
            BTreeMap::from([
                ("page".into(), (index + 1).to_string()),
                ("page_size".into(), "48".into()),
                ("keyword".into(), "".into()),
                ("provider".into(), "".into()),
                ("model_type".into(), "chat".into()),
                ("sort_by".into(), "name".into()),
                ("sort_order".into(), "asc".into()),
            ])
        );
        for header in [
            "authorization",
            "proxy-authorization",
            "cookie",
            "x-api-key",
            "api-key",
        ] {
            assert!(!request.headers.contains_key(header), "unexpected {header}");
        }
    }
}

#[tokio::test]
async fn intelligence_omits_invalid_scores_and_preserves_metadata() {
    let fixture = fixture(vec![page(
        json!(8),
        vec![
            row("zero", json!(0)),
            json!({"model_id":"missing"}),
            row("null", Value::Null),
            row("negative", json!(-0.1)),
            row("string", json!("12")),
            row("boolean", json!(true)),
            row("object", json!({"value":10})),
            json!({"model_id":"vendor/model", "aa_intelligence_index":42.5,"aa_index_id":"claude-fable-5-1",
            "aa_index_version":"v4", "aa_intelligence_desc":"智能指数说明", "aa_updated_at":1796124324}),
        ],
    )])
    .await;
    assert_eq!(
        intelligence_for(&fixture.endpoint).await.unwrap(),
        json!({"models":{
            "zero":{"score":0.0,"version":null,"description":null,"indexId":null,"updatedAt":null},
            "vendor/model":{"score":42.5,"version":"v4","description":"智能指数说明","indexId":"claude-fable-5-1","updatedAt":1796124324.0}
        }})
    );
}

#[tokio::test]
async fn intelligence_empty_catalog_is_valid() {
    let fixture = fixture(vec![page(json!(0), vec![])]).await;
    assert_eq!(
        intelligence_for(&fixture.endpoint).await.unwrap(),
        json!({"models":{}})
    );
}

#[tokio::test]
async fn intelligence_rejects_bad_totals_and_response_contracts() {
    let mut cases = vec![
        (503, "{}".into()),
        (302, "{}".into()),
        (200, "not json".into()),
        (200, json!({"code":"1","data":{"total":0,"models":[]}}).to_string()),
        (200, json!({"code":0,"data":{"total":0,"models":[]}}).to_string()),
        (200, json!({"code":"0"}).to_string()),
        (200, json!({"code":"0","data":{"models":[]}}).to_string()),
        page(json!(0), vec![row("unexpected", json!(1))]),
        page(json!(1), vec![]),
        page(json!(1), vec![json!({"id":"wrong-field","aa_intelligence_index":5})]),
        page(json!(1), vec![row(" ", json!(5))]),
        page(json!(49), (0..49).map(|i| row(&i.to_string(), json!(1))).collect()),
        (200, r#"{"code":"0","data":{"total":1,"models":[{"model_id":"infinite","aa_intelligence_index":1e999}]}}"#.into()),
    ];
    for total in [json!(-1), json!(1.5), json!("1"), Value::Null, json!(true)] {
        cases.push(page(total, vec![]));
    }
    for response in cases {
        let fixture = fixture(vec![response]).await;
        assert_eq!(
            intelligence_for(&fixture.endpoint).await.unwrap_err().code,
            ErrorCode::ProviderError as i64
        );
    }
}

#[tokio::test]
async fn intelligence_never_returns_partial_results_on_later_page_failure() {
    for second in [
        page(json!(3), vec![row("second", json!(2))]),
        page(json!(2), vec![]),
        page(json!(2), vec![row("first", json!(2))]),
        page(
            json!(2),
            vec![row("second", json!(2)), row("third", json!(3))],
        ),
        (500, "{}".into()),
        (200, "{}".into()),
    ] {
        let fixture = fixture(vec![page(json!(2), vec![row("first", json!(1))]), second]).await;
        assert_eq!(
            intelligence_for(&fixture.endpoint).await.unwrap_err().code,
            ErrorCode::ProviderError as i64
        );
        assert_eq!(fixture.requests.lock().unwrap().len(), 2);
    }
}

#[tokio::test]
async fn intelligence_connection_failures_are_rpc_errors() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!(
        "http://{}/v1/models/details",
        listener.local_addr().unwrap()
    );
    drop(listener);
    assert_eq!(
        intelligence_for(&endpoint).await.unwrap_err().code,
        ErrorCode::ProviderError as i64
    );
}

#[tokio::test]
async fn intelligence_rpc_rejects_user_controlled_urls_before_http() {
    use miniq_models::mock::MockProvider;
    use miniq_protocol::RpcRequest;
    let state = crate::state::AppState::new(
        miniq_memory::Store::open_in_memory().unwrap(),
        "private-daemon-token".into(),
        Arc::new(MockProvider::text("test")),
    );
    for params in [
        json!({"url":"http://127.0.0.1:1"}),
        json!({"page":2}),
        json!([]),
    ] {
        let request: RpcRequest = serde_json::from_value(json!({
            "jsonrpc":"2.0", "id":7, "method":"model.intelligence", "params":params
        }))
        .unwrap();
        let response = crate::gateway::dispatch(&state, request).await;
        assert_eq!(
            response.error.unwrap().code,
            ErrorCode::InvalidParams as i64
        );
    }
    assert_eq!(ENDPOINT, "https://oneapi.zaiwenai.com/v1/models/details");
}
