use super::*;
use crate::connection::LocalDaemonEndpoint;
use futures_util::{SinkExt, StreamExt};
use miniq_skills::SkillStore;
use std::sync::Arc;
use tokio_tungstenite::tungstenite::Message;

fn markdown(name: &str) -> String {
    format!("---\nname: {name}\ndisplayName: 复用文档技能\ndescription: 生成完整文档\nversion: 1\nallowedTools: [file_read]\nagents:\n  - role: 审核\n    model: test-model\n---\n\n{}最后一行🦀\n", "完整步骤及模板要求。\n".repeat(4000))
}
#[test]
fn skill_editor_preserves_all_text_and_rejects_nul_instead_of_truncating() {
    let content = markdown("complete-document");
    let display = editable(&content).unwrap();
    assert_eq!(display.replace("\r\n", "\n"), content);
    assert_eq!(editable(&display).unwrap(), display);
    assert!(editable("开始\0后续内容").is_err());
}

#[test]
fn skill_display_rename_keeps_stable_name_and_body() {
    let content = markdown("stable-skill");
    let renamed = rename_display_name(&content, "新的技能名称").unwrap();
    let (meta, body) = parse_skill_md(&renamed).unwrap();
    assert_eq!(meta.name, "stable-skill");
    assert_eq!(meta.display_name.as_deref(), Some("新的技能名称"));
    assert!(body.contains("最后一行🦀"));
    assert!(rename_display_name(&content, "  ").is_err());
    assert!(rename_display_name(&content, "换行\n名称").is_err());
}
#[test]
fn skill_invocation_uses_the_stable_name_and_respects_disabled_state() {
    let (meta, _) = parse_skill_md(&markdown("document-skill")).unwrap();
    let mut skill = Skill {
        meta,
        enabled: true,
        source: "user".into(),
    };
    assert_eq!(skill.invocation().unwrap(), "使用技能「document-skill」：");
    assert!(skill.label().starts_with("[启用]"));
    assert!(skill.label().contains("复用文档技能"));
    skill.enabled = false;
    assert!(skill.label().starts_with("[停用]"));
    assert!(skill.invocation().is_err());
}

#[test]
fn chinese_stable_name_is_accepted_by_the_win7_skill_model() {
    let (meta, _) = parse_skill_md(&markdown("中文文档整理")).unwrap();
    let skill = Skill {
        meta,
        enabled: true,
        source: "user".into(),
    };
    assert_eq!(skill.meta.name, "中文文档整理");
    assert!(matches_skill_query(&skill, "中文文档"));
    assert_eq!(skill.invocation().unwrap(), "使用技能「中文文档整理」：");
    assert!(skill.label().contains("中文文档整理"));
}

#[test]
fn skill_search_matches_name_display_name_and_description_case_insensitively() {
    let (meta, _) = parse_skill_md(&markdown("weekly-report")).unwrap();
    let skill = Skill {
        meta,
        enabled: true,
        source: "user".into(),
    };
    assert!(matches_skill_query(&skill, "weekly"));
    assert!(matches_skill_query(&skill, "复用文档"));
    assert!(matches_skill_query(&skill, "生成完整文档"));
    assert!(matches_skill_query(&skill, " WEEKLY "));
    assert!(!matches_skill_query(&skill, "不存在的技能"));
}
#[test]
fn skill_import_keeps_sidecars_and_remains_available_after_moving_projects() {
    let data = tempfile::tempdir().unwrap();
    let package = tempfile::tempdir().unwrap();
    let root = package.path().join("用户技能");
    std::fs::create_dir_all(root.join("templates")).unwrap();
    std::fs::write(root.join("SKILL.md"), markdown("portable-document")).unwrap();
    std::fs::write(root.join("templates/source.docx"), b"complete template").unwrap();
    let selected = root.join("SKILL.md");
    assert_eq!(import_directory(selected.to_str().unwrap()).unwrap(), root);
    let store = SkillStore::new(data.path(), vec![]);
    store
        .import_directory(import_directory(selected.to_str().unwrap()).unwrap())
        .unwrap();
    drop(package);
    let second_project = tempfile::tempdir().unwrap();
    let detail = store
        .read(Some(second_project.path()), "portable-document")
        .unwrap();
    assert_eq!(detail.files, ["templates/source.docx"]);
    let copied = Path::new(detail.skill_dir.as_ref().unwrap()).join("templates/source.docx");
    assert_eq!(std::fs::read(copied).unwrap(), b"complete template");
    assert_eq!(
        detail.skill.meta.agents[0].model.as_deref(),
        Some("test-model")
    );
    let reopened = SkillStore::new(data.path(), vec![]);
    assert!(reopened
        .discover(Some(second_project.path()))
        .iter()
        .any(|skill| skill.meta.name == "portable-document"));
    let zip = data.path().join("package.zip");
    std::fs::write(&zip, b"archive").unwrap();
    assert!(import_directory(zip.to_str().unwrap())
        .unwrap_err()
        .contains("先解压"));
}

async fn mock_client(result: Value) -> (RpcClient, tokio::task::JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = LocalDaemonEndpoint {
        port: listener.local_addr().unwrap().port(),
        token: "test".into(),
    };
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        while let Some(Ok(Message::Text(text))) = socket.next().await {
            let request: Value = serde_json::from_str(&text).unwrap();
            socket
                .send(Message::Text(
                    json!({"jsonrpc":"2.0","id":request["id"],"result":result})
                        .to_string()
                        .into(),
                ))
                .await
                .unwrap();
        }
    });
    (RpcClient::connect(&endpoint).await.unwrap(), server)
}

#[tokio::test]
async fn skill_rpc_distill_save_list_read_and_enable_share_the_global_store() {
    let data = tempfile::tempdir().unwrap();
    let store = Arc::new(SkillStore::new(data.path(), vec![]));
    let draft = markdown("summarized-skill");
    let expected = draft.clone();
    let saved_store = store.clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = LocalDaemonEndpoint {
        port: listener.local_addr().unwrap().port(),
        token: "test".into(),
    };
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        while let Some(Ok(Message::Text(text))) = socket.next().await {
            let request: Value = serde_json::from_str(&text).unwrap();
            let p = &request["params"];
            let result = match request["method"].as_str().unwrap() {
                "skill.distill" => {
                    assert_eq!(p, &json!({"sessionId":"original-session"}));
                    json!({"id":"job","sessionId":"original-session","state":"running"})
                }
                "skill.job.get" => {
                    assert_eq!(p, &json!({"jobId":"job","sessionId":"original-session"}));
                    json!({"id":"job","sessionId":"original-session","state":"completed","result":{"skipped":false,"content":expected}})
                }
                "skill.save" => {
                    assert_eq!(p["force"], false);
                    let meta = saved_store.save(p["content"].as_str().unwrap()).unwrap();
                    json!({"name":meta.name,"scope":"user","path":saved_store.user_root().join(&meta.name).join("SKILL.md")})
                }
                "skill.list" => {
                    assert_eq!(p, &json!({}));
                    json!({"skills":saved_store.discover(None)})
                }
                "skill.read" => serde_json::to_value(
                    saved_store.read(None, p["name"].as_str().unwrap()).unwrap(),
                )
                .unwrap(),
                "skill.setEnabled" => {
                    saved_store
                        .set_enabled(p["name"].as_str().unwrap(), p["enabled"].as_bool().unwrap())
                        .unwrap();
                    p.clone()
                }
                method => panic!("unexpected {method}"),
            };
            socket
                .send(Message::Text(
                    json!({"jsonrpc":"2.0","id":request["id"],"result":result})
                        .to_string()
                        .into(),
                ))
                .await
                .unwrap();
        }
    });
    let client = RpcClient::connect(&endpoint).await.unwrap();
    let Outcome::Draft { content, origin } =
        execute(&client, Operation::Distill("original-session".into()))
            .await
            .unwrap()
    else {
        panic!("expected draft")
    };
    assert!(origin.contains("original-session"));
    assert_eq!(content.replace("\r\n", "\n"), draft);
    assert!(store.discover(None).is_empty(), "drafting must not install");
    let Outcome::Saved(saved) = execute(&client, Operation::Save(content)).await.unwrap() else {
        panic!("expected saved")
    };
    assert_eq!(saved.name, "summarized-skill");
    let project = tempfile::tempdir().unwrap();
    assert!(store.read(Some(project.path()), &saved.name).is_ok());
    let Outcome::List(list) = execute(&client, Operation::List).await.unwrap() else {
        panic!("expected list")
    };
    assert!(list[0].invocation().is_err());
    execute(&client, Operation::Enable("summarized-skill".into(), true))
        .await
        .unwrap();
    let Outcome::List(list) = execute(&client, Operation::List).await.unwrap() else {
        panic!("expected enabled list")
    };
    assert_eq!(
        list[0].invocation().unwrap(),
        "使用技能「summarized-skill」："
    );
    let Outcome::Draft { content, .. } = execute(&client, Operation::Read(saved.name.clone()))
        .await
        .unwrap()
    else {
        panic!("expected detail")
    };
    let (meta, body) = parse_skill_md(&content).unwrap();
    assert_eq!(meta.agents[0].role, "审核");
    assert!(body.ends_with("最后一行🦀\r\n"));
    execute(&client, Operation::Enable(saved.name, false))
        .await
        .unwrap();
    assert!(!store.discover(None)[0].enabled);
    server.abort();
}
#[tokio::test]
async fn skill_rpc_rejects_foreign_jobs_skips_and_unconfirmed_saves() {
    for result in [
        json!({"id":"job","sessionId":"another-session","state":"completed","result":{"content":markdown("wrong-skill")}}),
        json!({"id":"job","sessionId":"a","state":"completed","result":{"skipped":true,"reason":"没有可复用的流程"}}),
        json!({"id":"job","sessionId":"a","state":"failed","error":"model unavailable"}),
    ] {
        let (client, server) = mock_client(result).await;
        assert!(execute(&client, Operation::Distill("a".into()))
            .await
            .is_err());
        server.abort();
    }
    let (client, server) =
        mock_client(json!({"name":"x","path":"C:/wrong","scope":"project"})).await;
    assert!(execute(&client, Operation::Save(markdown("test-skill")))
        .await
        .is_err());
    assert!(execute(&client, Operation::Save("invalid draft".into()))
        .await
        .is_err());
    server.abort();
}

#[tokio::test]
async fn skill_rpc_imports_the_definition_with_its_whole_folder() {
    let source = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    std::fs::create_dir(source.path().join("templates")).unwrap();
    std::fs::write(
        source.path().join("SKILL.md"),
        markdown("imported-template"),
    )
    .unwrap();
    std::fs::write(source.path().join("templates/input.txt"), "完整模板内容").unwrap();
    let directory = source.path().to_path_buf();
    let store = Arc::new(SkillStore::new(data.path(), vec![]));
    let installed = store.clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = LocalDaemonEndpoint {
        port: listener.local_addr().unwrap().port(),
        token: "test".into(),
    };
    let server = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
        let Some(Ok(Message::Text(text))) = socket.next().await else {
            panic!("missing import")
        };
        let request: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(request["method"], "skill.import");
        assert_eq!(request["params"], json!({"path":directory}));
        let imported = installed.import_directory(&directory).unwrap();
        let skills = installed.discover(None);
        socket
            .send(Message::Text(
            json!({"jsonrpc":"2.0","id":request["id"],"result":{"imported":imported,"skills":skills}})
                    .to_string()
                    .into(),
            ))
            .await
            .unwrap();
        // Keep the connection alive until the client has processed its reply.
        while socket.next().await.is_some() {}
    });
    let client = RpcClient::connect(&endpoint).await.unwrap();
    let file = source.path().join("SKILL.md");
    let Outcome::Imported { imported, skills } =
        execute(&client, Operation::Import(file.to_str().unwrap().into()))
            .await
            .unwrap()
    else {
        panic!("expected import receipt")
    };
    assert_eq!(imported[0].name, "imported-template");
    assert!(skills
        .iter()
        .any(|skill| skill.meta.name == "imported-template"));
    drop(source);
    let detail = store.read(None, "imported-template").unwrap();
    assert_eq!(detail.files, ["templates/input.txt"]);
    assert_eq!(
        std::fs::read_to_string(
            store
                .user_root()
                .join("imported-template/templates/input.txt")
        )
        .unwrap(),
        "完整模板内容"
    );
    server.abort();
}
