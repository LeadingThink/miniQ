use super::*;
use miniq_models::{mock::MockProvider, ChatDelta};
use miniq_protocol::{MemorySettings, MemoryWriteParams, Role};
use serde_json::json;

fn fixture(provider: Arc<MockProvider>) -> (AppState, String, String) {
    let state = AppState::new(
        miniq_memory::Store::open_in_memory().unwrap(),
        "test".into(),
        provider,
    );
    let ws = state
        .store
        .create_workspace("D:/memory-test", "memory")
        .unwrap();
    let chat = state.store.create_session(&ws.id, "memory").unwrap();
    (state, ws.id, chat.id)
}
fn request() -> CompletionRequest {
    CompletionRequest {
        context_compact_threshold: Some(10000),
        trace: Default::default(),
        messages: vec![
            ChatMessage::system("system"),
            ChatMessage::user("写一份报告"),
        ],
        tools: vec![],
        temperature: None,
        max_output_tokens: None,
    }
}
fn save(state: &AppState) -> miniq_protocol::MemoryRecord {
    let p: MemoryWriteParams = serde_json::from_value(
        json!({"target":{"scope":"global"},"content":"工作报告先给结论","kind":"preference"}),
    )
    .unwrap();
    state.store.write_memory(&p, None).unwrap().memory.unwrap()
}

async fn complete_turn(state: &AppState, session: &str, text: &str) {
    state
        .store
        .append_message(session, Role::User, text)
        .unwrap();
    let mut events = state.events.subscribe();
    let cancel = state.begin_turn(session).unwrap();
    crate::turn::spawn_turn(state.clone(), session.into(), cancel, None);
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            match events.recv().await.unwrap() {
                miniq_protocol::Event::TurnCompleted { .. } => break,
                miniq_protocol::Event::TurnFailed { error, .. } => panic!("{error}"),
                _ => {}
            }
        }
    })
    .await
    .unwrap();
}
#[tokio::test]
async fn memory_recall_only_enters_task_wire_requests_and_deletion_revalidates() {
    let mock = Arc::new(MockProvider::new(vec![vec![], vec![], vec![]]));
    let (state, _, session) = fixture(mock.clone());
    let row = save(&state);
    let provider = MemoryProvider::new(
        mock.clone(),
        state.clone(),
        &session,
        "报告",
        state.store.memory_generation().unwrap(),
    )
    .unwrap();
    let original = request();
    let _ = provider.stream_complete(original.clone()).await.unwrap();
    let mut summary = original.clone();
    summary.trace.purpose = ModelCallPurpose::Compaction;
    let _ = provider.stream_complete(summary).await.unwrap();
    state
        .store
        .delete_memory(&miniq_protocol::MemoryDeleteParams {
            target: miniq_protocol::MemoryTarget::Global {},
            id: row.id,
            expected_updated_at: row.updated_at,
            expected_content: row.content,
        })
        .unwrap();
    let _ = provider.stream_complete(original.clone()).await.unwrap();
    let calls = mock.requests.lock().unwrap();
    assert!(calls[0]
        .messages
        .iter()
        .any(|m| m.content.contains("工作报告先给结论")));
    assert!(calls[0].context_compact_threshold.is_none());
    for call in &calls[1..] {
        assert!(!call
            .messages
            .iter()
            .any(|m| m.content.contains("工作报告先给结论")));
    }
    assert_eq!(original.messages.len(), 2);
}
#[tokio::test]
async fn completion_reviews_receive_the_same_current_user_constraints_as_task_requests() {
    let mock = Arc::new(MockProvider::new(vec![vec![], vec![]]));
    let (state, _, session) = fixture(mock.clone());
    save(&state);
    let provider = MemoryProvider::new(
        mock.clone(),
        state.clone(),
        &session,
        "报告",
        state.store.memory_generation().unwrap(),
    )
    .unwrap();
    for purpose in [ModelCallPurpose::Task, ModelCallPurpose::CompletionReview] {
        let mut request = request();
        request.trace.purpose = purpose;
        let _ = provider.stream_complete(request).await.unwrap();
    }
    let calls = mock.requests.lock().unwrap();
    assert_eq!(calls[0].messages[1].content, calls[1].messages[1].content);
    assert!(calls[1].messages[1].content.contains("工作报告先给结论"));
}

#[tokio::test]
async fn memory_is_used_by_real_turn_but_not_saved_in_snapshot() {
    let mock = Arc::new(MockProvider::text("报告已完成。"));
    let (state, _, session) = fixture(mock.clone());
    save(&state);
    complete_turn(&state, &session, "写报告").await;
    let requests = mock.requests.lock().unwrap();
    assert!(requests[0]
        .messages
        .iter()
        .any(|m| m.content.contains("工作报告先给结论")));
    let snapshot = state.store.get_model_context(&session).unwrap().unwrap();
    assert!(!snapshot.history.to_string().contains("工作报告先给结论"));
}

#[tokio::test]
async fn memory_normal_chat_extracts_and_injects_shared_preferences_without_tools() {
    let extraction = json!([
        {"content":"用户习惯先看结论再看解释", "kind":"global_preference",
         "key":"user.explanation.order", "evidence":"我习惯先看结论再看解释"},
        {"content":"这个项目的代码注释用英文", "kind":"preference",
         "key":"project.comments.language", "evidence":"这个项目的代码注释用英文"}
    ])
    .to_string();
    let mock = Arc::new(MockProvider::new(vec![
        vec![ChatDelta::Text("好的。".into())],
        vec![ChatDelta::Text(extraction)],
        vec![ChatDelta::Text("结论：可以。".into())],
    ]));
    let (state, _, writer) = fixture(mock.clone());
    state
        .store
        .update_memory_settings(&MemorySettings {
            recall_enabled: true,
            auto_save: true,
        })
        .unwrap();
    complete_turn(
        &state,
        &writer,
        "我习惯先看结论再看解释。这个项目的代码注释用英文。",
    )
    .await;
    let job = state.store.claim_memory_job().unwrap().unwrap();
    worker::process(&state, &job).await.unwrap();
    let other = state
        .store
        .create_workspace("D:/other-memory-project", "other")
        .unwrap();
    let reader = state.store.create_session(&other.id, "new chat").unwrap();
    complete_turn(&state, &reader.id, "帮我检查一个函数").await;

    let requests = mock.requests.lock().unwrap();
    assert_eq!(requests.len(), 3);
    assert_eq!(
        requests[1].trace.purpose,
        ModelCallPurpose::MemoryExtraction
    );
    assert!(requests[1].tools.is_empty());
    assert_eq!(requests[2].trace.purpose, ModelCallPurpose::Task);
    let context = requests[2]
        .messages
        .iter()
        .find(|m| m.content.starts_with("Saved background data"))
        .unwrap();
    assert!(context.content.contains("用户习惯先看结论再看解释"));
    assert!(!context.content.contains("代码注释用英文"));
    assert!(requests.iter().all(|r| r
        .messages
        .iter()
        .all(|m| m.role != miniq_models::ChatRole::Tool)));
    drop(requests);
    let snapshot = state.store.get_model_context(&reader.id).unwrap().unwrap();
    assert!(!snapshot
        .history
        .to_string()
        .contains("用户习惯先看结论再看解释"));
}
#[tokio::test]
async fn memory_extraction_respects_approval_and_uses_source_evidence() {
    let mock = Arc::new(MockProvider::text(
        r#"[{"content":"工作报告先给结论","kind":"preference","key":"user.report.order","evidence":"以后工作报告先给结论"}]"#,
    ));
    let (state, ws, session) = fixture(mock.clone());
    state
        .store
        .update_memory_settings(&MemorySettings {
            recall_enabled: true,
            auto_save: true,
        })
        .unwrap();
    state
        .store
        .append_message(&session, Role::User, "以后工作报告先给结论")
        .unwrap();
    state
        .store
        .record_turn_outcome(&session, "completed", None)
        .unwrap();
    let job = state.store.claim_memory_job().unwrap().unwrap();
    state
        .store
        .set_session_approval_mode(&session, Some(miniq_protocol::ApprovalMode::AlwaysAsk))
        .unwrap();
    assert!(worker::process(&state, &job).await.is_err());
    assert!(mock.requests.lock().unwrap().is_empty());
    state
        .store
        .set_session_approval_mode(&session, Some(miniq_protocol::ApprovalMode::Auto))
        .unwrap();
    worker::process(&state, &job).await.unwrap();
    let rows = state.store.search_memories(Some(&ws), "报告", 10).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].origin, "extracted");
    assert_eq!(rows[0].scope, "workspace");
    assert_eq!(
        mock.requests.lock().unwrap()[0].trace.purpose,
        ModelCallPurpose::MemoryExtraction
    );
    assert!(state.store.claim_memory_job().unwrap().is_none());
}
#[tokio::test]
async fn memory_extraction_invalid_evidence_never_advances_or_saves() {
    let mock = Arc::new(MockProvider::new(vec![vec![ChatDelta::Text(
        r#"[{"content":"已完成发布","kind":"fact","key":"release","evidence":"任务成功"}]"#.into(),
    )]]));
    let (state, ws, session) = fixture(mock);
    state
        .store
        .update_memory_settings(&MemorySettings {
            recall_enabled: true,
            auto_save: true,
        })
        .unwrap();
    state
        .store
        .append_message(&session, Role::User, "项目使用 Rust")
        .unwrap();
    state
        .store
        .record_turn_outcome(&session, "completed", None)
        .unwrap();
    let job = state.store.claim_memory_job().unwrap().unwrap();
    assert!(worker::process(&state, &job).await.is_err());
    assert!(state
        .store
        .search_memories(Some(&ws), "", 10)
        .unwrap()
        .is_empty());
    state.store.commit_memory_job(&job, &[]).unwrap();
}

#[tokio::test]
async fn memory_project_tool_refreshes_live_state_and_obeys_source_opt_out() {
    use miniq_models::{ProviderContext, ToolCallRequest};
    use miniq_protocol::{PlanTask, PlanTaskStatus, SessionMemorySettings};
    use miniq_tools::Tool;

    let mock = Arc::new(MockProvider::new(vec![vec![], vec![], vec![]]));
    let (state, workspace, session) = fixture(mock.clone());
    let source = state.store.create_session(&workspace, "交付报告").unwrap();
    let mut plan = vec![PlanTask {
        content: "交付报告".into(),
        status: PlanTaskStatus::Pending,
    }];
    state.store.set_session_plan(&source.id, &plan).unwrap();
    let ctx = miniq_tools::ToolContext::new("D:/memory-test".into()).with_memory(
        Some(state.store.clone()),
        Some(workspace),
        Some(session.clone()),
    );
    let args = json!({"sourceSessionId":source.id});
    let result = miniq_tools::MemoryProjectReadTool
        .execute(&ctx, args.clone())
        .await
        .unwrap();
    let mut call = ChatMessage::assistant("");
    call.tool_calls.push(ToolCallRequest {
        id: "project".into(),
        name: "memory_project_read".into(),
        arguments: args.clone(),
    });
    let mut original = request();
    original.messages.extend([
        call,
        ChatMessage::tool_result("project", result.to_string()),
    ]);
    let mut private = ChatMessage::assistant("state inspected");
    private.provider_context = Some(ProviderContext {
        protocol: miniq_protocol::ApiProtocol::Responses,
        data: json!({"encrypted":"private"}),
    });
    original.messages.push(private);
    let provider = MemoryProvider::for_tools(
        mock.clone(),
        state.clone(),
        &session,
        state.store.memory_generation().unwrap(),
    );
    let _ = provider.stream_complete(original.clone()).await.unwrap();
    plan[0].status = PlanTaskStatus::Completed;
    state.store.set_session_plan(&source.id, &plan).unwrap();
    let _ = provider.stream_complete(original.clone()).await.unwrap();
    state
        .store
        .update_session_memory_settings(&SessionMemorySettings {
            session_id: source.id,
            enabled: false,
        })
        .unwrap();
    assert!(miniq_tools::MemoryProjectReadTool
        .execute(&ctx, args)
        .await
        .is_err());
    let _ = provider.stream_complete(original).await.unwrap();
    let requests = mock.requests.lock().unwrap();
    let summaries = requests
        .iter()
        .map(|request| {
            let message = request
                .messages
                .iter()
                .find(|m| m.tool_call_id.as_deref() == Some("project"))
                .unwrap();
            serde_json::from_str::<serde_json::Value>(&message.content).unwrap()["projectSummary"]
                .clone()
        })
        .collect::<Vec<_>>();
    assert_eq!(summaries[0]["plan"][0]["status"], "pending");
    assert_eq!(summaries[1]["plan"][0]["status"], "completed");
    assert!(summaries[2].is_null());
    assert!(requests[2]
        .messages
        .iter()
        .all(|m| m.provider_context.is_none()));
}

#[tokio::test]
async fn conversation_history_reaches_the_model_only_after_a_scoped_tool_call() {
    let store = miniq_memory::Store::open_in_memory().unwrap();
    let workspace = store
        .create_workspace("D:/history-test", "history")
        .unwrap();
    let source = store.create_session(&workspace.id, "构建记录").unwrap();
    store
        .append_message(&source.id, Role::User, "运行构建 token=private-value")
        .unwrap();
    store
        .append_message(&source.id, Role::Assistant, "已生成配置文件")
        .unwrap();
    let reader = store.create_session(&workspace.id, "新会话").unwrap();
    let mock = Arc::new(MockProvider::new(vec![
        vec![ChatDelta::ToolCall(miniq_models::ToolCallRequest {
            id: "read".into(),
            name: "conversation_history".into(),
            arguments: json!({"sourceSessionId":source.id}),
        })],
        vec![ChatDelta::Text("已读取".into())],
    ]));
    let state = AppState::new(store, "test".into(), mock.clone());
    complete_turn(&state, &reader.id, "读下构建记录").await;
    let requests = mock.requests.lock().unwrap();
    assert!(requests[0]
        .tools
        .iter()
        .any(|tool| tool.name == "conversation_history"));
    assert!(!requests[0]
        .messages
        .iter()
        .any(|m| m.content.contains("已生成配置文件")));
    let result = requests[1]
        .messages
        .iter()
        .find(|m| m.role == miniq_models::ChatRole::Tool)
        .unwrap();
    assert!(result.content.contains("运行构建"));
    assert!(result.content.contains("已生成配置文件"));
    assert!(!result.content.contains("private-value"));
}
