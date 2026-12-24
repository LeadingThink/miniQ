use super::*;
use crate::file::FileReadTool;
use miniq_skills::SkillStore;
use std::sync::Arc;

struct Fixture {
    ctx: ToolContext,
    resource: std::path::PathBuf,
    _data: tempfile::TempDir,
    _workspace: tempfile::TempDir,
}
fn fixture() -> Fixture {
    let data = tempfile::tempdir().unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let source = tempfile::tempdir().unwrap();
    std::fs::create_dir(source.path().join("templates")).unwrap();
    std::fs::write(
        source.path().join("SKILL.md"),
        "---\nname: reusable-doc\ndescription: 生成文档\n---\n使用 templates/requirements.txt\n",
    )
    .unwrap();
    std::fs::write(
        source.path().join("templates/requirements.txt"),
        "完整模板要求🦀",
    )
    .unwrap();
    let store = Arc::new(SkillStore::new(data.path(), vec![]));
    store.import_directory(source.path()).unwrap();
    store.set_enabled("reusable-doc", true).unwrap();
    let resource = store
        .user_root()
        .join("reusable-doc/templates/requirements.txt");
    let ctx = ToolContext::new(workspace.path().into()).with_skills(Some(store));
    Fixture {
        ctx,
        resource,
        _data: data,
        _workspace: workspace,
    }
}
#[tokio::test]
async fn skill_resources_are_readable_from_another_project_without_granting_write_access() {
    let f = fixture();
    let input = json!({"path":f.resource});
    assert_eq!(
        FileReadTool.evaluate_risk(&f.ctx, &input).level,
        RiskLevel::Low
    );
    let output = FileReadTool.execute(&f.ctx, input).await.unwrap();
    assert_eq!(output["content"], "完整模板要求🦀");
    assert!(f.ctx.resolve_path(f.resource.to_str().unwrap()).is_err());
    assert!(f
        .ctx
        .resolve_read_path(f._data.path().join("skills-state.json").to_str().unwrap())
        .is_err());
}
#[test]
fn disabled_skills_and_unregistered_sibling_directories_do_not_grant_resource_access() {
    let f = fixture();
    f.ctx
        .skills
        .as_ref()
        .unwrap()
        .set_enabled("reusable-doc", false)
        .unwrap();
    assert!(f
        .ctx
        .resolve_read_path(f.resource.to_str().unwrap())
        .is_err());
    let sibling = f._data.path().join("skills/not-a-skill/private.txt");
    std::fs::create_dir_all(sibling.parent().unwrap()).unwrap();
    std::fs::write(&sibling, "private").unwrap();
    assert!(f.ctx.resolve_read_path(sibling.to_str().unwrap()).is_err());
    f.ctx
        .skills
        .as_ref()
        .unwrap()
        .set_enabled("reusable-doc", true)
        .unwrap();
    assert!(f
        .ctx
        .resolve_read_path(f.resource.to_str().unwrap())
        .is_ok());
}
#[cfg(unix)]
#[test]
fn skill_resource_symlinks_cannot_escape_the_registered_package() {
    use std::os::unix::fs::symlink;
    let f = fixture();
    let outside = f._data.path().join("private.txt");
    std::fs::write(&outside, "private").unwrap();
    let link = f.resource.parent().unwrap().join("escape.txt");
    symlink(outside, &link).unwrap();
    assert!(f.ctx.resolve_read_path(link.to_str().unwrap()).is_err());
}

#[tokio::test]
async fn skill_word_templates_can_be_read_after_import_without_becoming_writable() {
    use crate::doc::{DocReadTool, DocWriteTool};
    let data = tempfile::tempdir().unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let source = tempfile::tempdir().unwrap();
    std::fs::write(
        source.path().join("SKILL.md"),
        "---\nname: word-template\ndescription: 复用 Word 模板\n---\n读取 template.docx\n",
    )
    .unwrap();
    DocWriteTool
        .execute(
            &ToolContext::new(source.path().into()),
            json!({
                "path":"template.docx","content":"# 材料清单\n完整的 Word 模板内容。"
            }),
        )
        .await
        .unwrap();
    let store = Arc::new(SkillStore::new(data.path(), vec![]));
    store.import_directory(source.path()).unwrap();
    store.set_enabled("word-template", true).unwrap();
    drop(source);
    let template = store.user_root().join("word-template/template.docx");
    let ctx = ToolContext::new(workspace.path().into()).with_skills(Some(store));
    let output = DocReadTool
        .execute(&ctx, json!({"path":template}))
        .await
        .unwrap();
    assert_eq!(output["kind"], "docx");
    assert!(output.to_string().contains("完整的 Word 模板内容"));
    assert!(ctx.resolve_path(template.to_str().unwrap()).is_err());
}
