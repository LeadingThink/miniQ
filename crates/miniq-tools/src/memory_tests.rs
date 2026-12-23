use super::*;
use std::sync::Arc;
fn fixture() -> (ToolContext, Arc<miniq_memory::Store>, Value) {
    let store = Arc::new(miniq_memory::Store::open_in_memory().unwrap());
    let workspace = store.create_workspace("/project", "project").unwrap();
    let session = store.create_session(&workspace.id, "chat").unwrap();
    let source = store
        .append_message(
            &session.id,
            miniq_protocol::Role::User,
            "以后工作报告先给结论；项目使用 cargo test",
        )
        .unwrap();
    let ctx = ToolContext::new("/project".into())
        .with_memory(
            Some(store.clone()),
            Some(workspace.id.clone()),
            Some(session.id.clone()),
        )
        .with_memory_source(Some(source.id))
        .with_tasks(Arc::new(crate::tasks::TaskManager::default()), &session.id);
    (
        ctx,
        store,
        json!({"scope":"workspace","workspaceId":workspace.id}),
    )
}
#[tokio::test]
async fn write_search_correct_forget_and_temporary_scope() {
    let (ctx, store, target) = fixture();
    let written = MemoryWriteTool
        .execute(
            &ctx,
            json!({"target":target,"content":"项目使用 cargo test"}),
        )
        .await
        .unwrap();
    assert_eq!(written["status"], "added");
    let results = MemorySearchTool
        .execute(&ctx, json!({"query":"cargo"}))
        .await
        .unwrap();
    assert_eq!(results["memories"].as_array().unwrap().len(), 1);
    let global = MemoryWriteTool
        .execute(
            &ctx,
            json!({"target":{"scope":"global"},"content":"工作报告先给结论","kind":"preference"}),
        )
        .await
        .unwrap();
    assert_eq!(global["memory"]["origin"], "explicit");
    let changed=MemoryWriteTool.execute(&ctx,json!({"target":target,"content":"项目使用 cargo nextest","replaces":{"id":written["memory"]["id"],"expectedRevision":1}})).await.unwrap();
    assert_eq!(changed["status"], "updated");
    let row = &changed["memory"];
    MemoryForgetTool.execute(&ctx,json!({"target":target,"id":row["id"],"expectedContent":row["content"],"expectedUpdatedAt":row["updatedAt"]})).await.unwrap();
    assert_eq!(
        MemorySearchTool
            .execute(&ctx, json!({"query":"nextest"}))
            .await
            .unwrap()["memories"],
        json!([])
    );
    store
        .update_session_memory_settings(&miniq_protocol::SessionMemorySettings {
            session_id: ctx.task_scope.clone(),
            enabled: false,
        })
        .unwrap();
    assert!(MemoryWriteTool
        .execute(&ctx, json!({"target":target,"content":"blocked"}))
        .await
        .is_err());
    assert!(MemorySearchTool
        .execute(&ctx, json!({"query":""}))
        .await
        .is_err());
}
#[tokio::test]
async fn schema_runtime_limits_and_workspace_boundary_match() {
    let (ctx, _store, _target) = fixture();
    for limit in [0, 101] {
        assert!(MemorySearchTool
            .execute(&ctx, json!({"query":"cargo","limit":limit}))
            .await
            .is_err());
    }
    assert_eq!(
        MemorySearchTool.parameters_schema()["properties"]["limit"]["maximum"],
        100.0
    );
    assert!(MemoryWriteTool
        .execute(
            &ctx,
            json!({"target":{"scope":"workspace","workspaceId":"other"},"content":"private"})
        )
        .await
        .is_err());
    assert!(MemoryWriteTool
        .execute(&ctx, json!({"target":{"scope":"session"},"content":"x"}))
        .await
        .is_err());
}

#[tokio::test]
async fn conversation_history_works_without_a_browser_and_pages_by_title_then_message() {
    use miniq_protocol::{Role, ToolCallStatus};
    let (ctx, store, _) = fixture();
    assert!(ctx.browser.is_none());
    let router = crate::default_router();
    let name = "conversation_history";
    let workspace = ctx.workspace_id.as_deref().unwrap();
    let first = store
        .create_session(workspace, "双摄 build · 分支")
        .unwrap();
    let second = store.create_session(workspace, "双摄 Build").unwrap();
    store
        .append_message(&first.id, Role::User, "检查配置")
        .unwrap();
    store
        .append_message(&first.id, Role::System, "private")
        .unwrap();
    store
        .append_message(&first.id, Role::Tool, "private")
        .unwrap();
    store
        .create_tool_call(
            &first.id,
            "shell_run",
            &json!({"command":"./build.sh","env":{"SECRET":"private"}}),
            None,
            ToolCallStatus::Succeeded,
        )
        .unwrap();
    store
        .append_message(&first.id, Role::Assistant, "完整回复\n第二行")
        .unwrap();

    let list = json!({"query":"双摄 b","limit":1});
    let page = router.dispatch(&ctx, name, list.clone()).await.unwrap();
    let mut next = list;
    next["before"] = page["nextCursor"].clone();
    let older = router.dispatch(&ctx, name, next).await.unwrap();
    let mut ids = [
        page["sessions"][0]["sessionId"].as_str().unwrap(),
        older["sessions"][0]["sessionId"].as_str().unwrap(),
    ];
    ids.sort();
    let mut expected = [first.id.as_str(), second.id.as_str()];
    expected.sort();
    assert_eq!(ids, expected);
    assert!(older["nextCursor"].is_null());
    assert!(!page.to_string().contains("完整回复"));

    let mut read = json!({"sourceSessionId":first.id,"limit":1});
    assert_eq!(
        router.evaluate(&ctx, name, &read).unwrap().level,
        RiskLevel::Medium
    );
    let latest = router.dispatch(&ctx, name, read.clone()).await.unwrap();
    assert_eq!(latest["records"][0]["content"], "完整回复\n第二行");
    read["before"] = latest["nextCursor"].clone();
    let prior = router.dispatch(&ctx, name, read).await.unwrap();
    assert_eq!(prior["records"][0]["content"], "检查配置");
    assert!(prior["nextCursor"].is_null());
    let commands = router
        .dispatch(
            &ctx,
            name,
            json!({"sourceSessionId":first.id,"includeCommands":true,"query":"build.sh"}),
        )
        .await
        .unwrap();
    assert_eq!(commands["records"][0]["command"], "./build.sh");
    assert_eq!(commands["records"][0]["status"], "succeeded");
    assert!(!commands.to_string().contains("private"));
}

#[tokio::test]
async fn conversation_history_enforces_scope_policy_and_schema_even_for_direct_ids() {
    use miniq_protocol::{Role, SessionForkMode, SessionMemorySettings};
    let (ctx, store, _) = fixture();
    let tool = crate::default_router().get("conversation_history").unwrap();
    let workspace = ctx.workspace_id.as_deref().unwrap();
    let source = store.create_session(workspace, "private").unwrap();
    store
        .append_message(&source.id, Role::Assistant, "private")
        .unwrap();
    let side = store
        .fork_session(
            &source.id,
            None,
            Some("private"),
            SessionForkMode::Side,
            Some("boundary"),
        )
        .unwrap();
    let other = store.create_workspace("/other", "other").unwrap();
    let foreign = store.create_session(&other.id, "private").unwrap();
    let archived = store.create_session(workspace, "archived").unwrap();
    store.set_session_archived(&archived.id, true).unwrap();
    store
        .update_session_memory_settings(&SessionMemorySettings {
            session_id: source.id.clone(),
            enabled: false,
        })
        .unwrap();
    assert_eq!(
        tool.execute(&ctx, json!({})).await.unwrap()["sessions"],
        json!([])
    );
    for id in [
        &foreign.id,
        &side.id,
        &source.id,
        &archived.id,
        &ctx.task_scope,
    ] {
        assert!(tool
            .execute(&ctx, json!({"sourceSessionId":id}))
            .await
            .is_err());
    }
    assert_eq!(
        tool.parameters_schema()["properties"]["limit"]["maximum"],
        100.0
    );
    for input in [
        json!({"limit":0}),
        json!({"limit":101}),
        json!({"workspaceId":other.id}),
        json!({"includeInternal":true}),
    ] {
        assert!(tool.execute(&ctx, input).await.is_err());
    }
    let mut settings = store.memory_settings().unwrap();
    settings.recall_enabled = false;
    store.update_memory_settings(&settings).unwrap();
    assert!(tool.execute(&ctx, json!({})).await.is_err());
}

#[tokio::test]
async fn conversation_history_only_exposes_valid_commands_under_a_separate_approval() {
    use miniq_protocol::ToolCallStatus;
    let (ctx, store, _) = fixture();
    let tool = crate::default_router().get("conversation_history").unwrap();
    let source = store
        .create_session(ctx.workspace_id.as_deref().unwrap(), "build")
        .unwrap();
    for commands in [
        json!(["make", "make savedefconfig"]),
        json!([{"private":"not a command"}]),
    ] {
        store
            .create_tool_call(
                &source.id,
                "shell_batch",
                &json!({"commands":commands,"env":{"TOKEN":"private"}}),
                None,
                ToolCallStatus::Failed,
            )
            .unwrap();
    }
    let mut read = json!({"sourceSessionId":source.id});
    let messages_only = tool.approval_scope(&ctx, &read);
    assert_eq!(
        tool.execute(&ctx, read.clone()).await.unwrap()["records"],
        json!([])
    );
    read["includeCommands"] = json!(true);
    assert_ne!(tool.approval_scope(&ctx, &read), messages_only);
    let result = tool.execute(&ctx, read.clone()).await.unwrap();
    assert_eq!(result["records"].as_array().unwrap().len(), 1);
    assert_eq!(
        result["records"][0]["commands"],
        json!(["make", "make savedefconfig"])
    );
    assert_eq!(result["records"][0]["status"], "failed");
    read["query"] = json!("private");
    assert_eq!(
        tool.execute(&ctx, read).await.unwrap()["records"],
        json!([])
    );
}
