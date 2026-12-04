use std::sync::Arc;
use std::time::Duration;

use miniq_agent::ToolExecutor;
use miniq_memory::Store;
use miniq_models::{mock::MockProvider, ToolCallRequest};
use miniq_protocol::{ErrorCode, Event, RpcRequest, RpcResponse};
use miniq_tools::ToolContext;
use serde_json::{json, Value};

use super::{dispatch, dispatch_authenticated_remote};
use crate::executor::{PermissionPolicy, SessionToolExecutor};
use crate::state::{AppState, ApprovalDecision, ApprovalMode};

fn spec() -> Value {
    json!({"parameter":{"label":"h","values":[0.01,1.2]},"x":[0,3],"y":[0,6],
           "series":[{"label":"secant","frames":[[[1,1],[1.01,1.02]],[[1,1],[2.2,4.84]]]}]})
}

fn state(store: Store) -> AppState {
    AppState::new(store, "test".into(), Arc::new(MockProvider::text("unused")))
}

async fn remote(state: &AppState, method: &str, params: Value) -> RpcResponse {
    dispatch_authenticated_remote(
        state,
        RpcRequest::new("test", method, Some(params)).with_origin(Some("remote:test-phone".into())),
    )
    .await
}

async fn decide_creation(
    executor: &Arc<SessionToolExecutor>,
    events: &mut tokio::sync::broadcast::Receiver<Event>,
    id: &str,
    decision: ApprovalDecision,
) -> Value {
    let task = tokio::spawn({
        let executor = executor.clone();
        let call = ToolCallRequest {
            id: id.into(),
            name: "create_chart_artifact".into(),
            arguments: json!({"title":"Test preview","spec":spec()}),
        };
        async move { executor.execute(&call).await.unwrap() }
    });
    let approval = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if let Event::ApprovalRequested {
                approval,
                tool_name,
                ..
            } = events.recv().await.unwrap()
            {
                assert_eq!(tool_name, "create_chart_artifact");
                break approval;
            }
        }
    })
    .await
    .unwrap();
    let app = &executor.state;
    assert!(app
        .store
        .list_artifacts(&executor.session_id)
        .unwrap()
        .is_empty());
    assert!(app.deliver_approval(&approval.id, decision));
    task.await.unwrap()
}

#[tokio::test]
async fn chart_artifact_persists_and_remote_read_is_scoped() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("db.sqlite");
    let app = state(Store::open(&db).unwrap());
    let workspace = app
        .store
        .create_workspace(dir.path().to_str().unwrap(), "test")
        .unwrap();
    let first = app.store.create_session(&workspace.id, "first").unwrap().id;
    let second = app
        .store
        .create_session(&workspace.id, "second")
        .unwrap()
        .id;
    app.store
        .set_session_approval_mode(&first, Some(ApprovalMode::AlwaysAsk))
        .unwrap();
    let mut events = app.events.subscribe();
    let executor = Arc::new(SessionToolExecutor {
        state: app.clone(),
        session_id: first.clone(),
        router: app.router.clone(),
        ctx: ToolContext::new(dir.path().into()).with_memory(
            Some(app.store.clone()),
            Some(workspace.id),
            Some(first.clone()),
        ),
        cancel: Default::default(),
        permission_policy: PermissionPolicy::Inherit,
        review_plan: Default::default(),
    });
    let search = executor
        .execute(&ToolCallRequest {
            id: "discover-preview-tool".into(),
            name: "tool_search".into(),
            arguments: json!({"query":"select:create_chart_artifact"}),
        })
        .await
        .unwrap();
    assert_eq!(search["total"], 1);
    assert_eq!(search["tools"][0]["name"], "create_chart_artifact");
    let required = search["tools"][0]["parameters"]["required"]
        .as_array()
        .unwrap();
    assert_eq!(required.len(), 2);
    assert!(required.contains(&json!("title")) && required.contains(&json!("spec")));

    let rejected =
        decide_creation(&executor, &mut events, "rejected", ApprovalDecision::Reject).await;
    assert_eq!(rejected["rejected"], true);
    assert!(app.store.list_artifacts(&first).unwrap().is_empty());
    let approved = decide_creation(
        &executor,
        &mut events,
        "approved",
        ApprovalDecision::Approve,
    )
    .await;
    let event = std::iter::from_fn(|| events.try_recv().ok())
        .find_map(|event| match event {
            Event::ArtifactCreated {
                session_id,
                artifact,
            } => Some((session_id, artifact)),
            _ => None,
        })
        .unwrap();
    assert_eq!(event.0, first);
    assert_eq!(approved, json!({"artifactId":event.1.id}));
    assert_eq!(event.1.kind, "interactive-chart");

    let artifact = app.store.list_artifacts(&first).unwrap().pop().unwrap();
    let ordinary_path = dir.path().join("ordinary.html");
    std::fs::write(&ordinary_path, "unregistered source").unwrap();
    let ordinary = app
        .store
        .create_artifact(&first, ordinary_path.to_str().unwrap(), "html", "ordinary")
        .unwrap();
    drop(executor);
    drop(app);
    let app = state(Store::open(&db).unwrap());
    let params = json!({"sessionId":first,"artifactId":artifact.id});
    let response = remote(&app, "session.readChartArtifact", params.clone()).await;
    let payload: Value =
        serde_json::from_str(response.result.unwrap()["content"].as_str().unwrap()).unwrap();
    let frames = |value: &Value| {
        serde_json::from_value::<Vec<Vec<[f64; 2]>>>(value["series"][0]["frames"].clone()).unwrap()
    };
    assert_eq!(frames(&payload), frames(&spec()));

    let response = dispatch(
        &app,
        RpcRequest::new("open", "session.open", Some(json!({"sessionId":first}))),
    )
    .await;
    let data = response.result.unwrap();
    assert_eq!(data["artifacts"][0]["id"], artifact.id);
    assert!(data["artifacts"][0].get("content").is_none());

    for params in [
        json!({"sessionId":second,"artifactId":artifact.id}),
        json!({"sessionId":first,"artifactId":ordinary.id}),
        json!({"sessionId":first,"artifactId":ordinary_path}),
        json!({"sessionId":first,"artifactId":"missing"}),
        json!({"sessionId":first,"artifactId":artifact.id,"path":ordinary_path}),
    ] {
        let response = remote(&app, "session.readChartArtifact", params).await;
        assert_eq!(
            response.error.unwrap().code,
            ErrorCode::InvalidParams as i64
        );
    }
    app.store.delete_session(&first).unwrap();
    let response = remote(&app, "session.readChartArtifact", params).await;
    assert_eq!(
        response.error.unwrap().code,
        ErrorCode::InvalidParams as i64
    );
}
