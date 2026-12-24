//! The native client uses the daemon's shared user skill store and job API.
use crate::rpc::RpcClient;
use miniq_skills::{parse_skill_md, render_skill_md, SkillMeta};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{path::Path, time::Duration};

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Skill {
    #[serde(flatten)]
    pub meta: SkillMeta,
    pub enabled: bool,
    pub source: String,
}
impl Skill {
    pub fn label(&self) -> String {
        let title = self.meta.display_name.as_deref().unwrap_or(&self.meta.name);
        format!(
            "{} {title} · {}",
            if self.enabled { "[启用]" } else { "[停用]" },
            self.meta.name
        )
        .replace('\0', "\\0")
    }
    pub fn invocation(&self) -> Result<String, String> {
        if !self.enabled {
            return Err("请先启用此技能".into());
        }
        Ok(format!("使用技能「{}」：", self.meta.name))
    }
}

pub fn matches_skill_query(skill: &Skill, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty()
        || skill.meta.name.to_lowercase().contains(&query)
        || skill
            .meta
            .display_name
            .as_deref()
            .unwrap_or("")
            .to_lowercase()
            .contains(&query)
        || skill.meta.description.to_lowercase().contains(&query)
}

#[derive(Debug, Deserialize)]
pub struct Saved {
    pub name: String,
    pub path: String,
    pub scope: String,
}
#[derive(Debug, Clone)]
pub enum Operation {
    List,
    Read(String),
    Save(String),
    Import(String),
    Distill(String),
    Enable(String, bool),
}
#[derive(Debug)]
pub enum Outcome {
    List(Vec<Skill>),
    Draft {
        content: String,
        origin: String,
    },
    Saved(Saved),
    Imported {
        imported: Vec<SkillMeta>,
        skills: Vec<Skill>,
    },
    Enabled,
}
#[derive(Deserialize)]
struct List {
    skills: Vec<Skill>,
}
#[derive(Deserialize)]
struct Detail {
    #[serde(flatten)]
    meta: SkillMeta,
    body: String,
    #[serde(default)]
    files: Vec<String>,
    #[serde(rename = "skillDir")]
    skill_dir: Option<String>,
}

pub fn editable(content: &str) -> Result<String, String> {
    if content.contains('\0') {
        return Err("技能包含 NUL 字符，无法在原生编辑框中完整显示".into());
    }
    Ok(content
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\n', "\r\n"))
}

/// Change the human-facing label while keeping the stable skill name and
/// directory unchanged. This preserves existing invocations and sidecar files.
pub fn rename_display_name(content: &str, display_name: &str) -> Result<String, String> {
    let display_name = display_name.trim();
    if display_name.is_empty() {
        return Err("技能显示名称不能为空".into());
    }
    if display_name.contains('\0') || display_name.contains(['\r', '\n']) {
        return Err("技能显示名称不能包含换行或 NUL 字符".into());
    }
    let (mut meta, body) = parse_skill_md(content).map_err(|error| error.to_string())?;
    meta.display_name = Some(display_name.to_owned());
    editable(&render_skill_md(&meta, &body))
}

/// Import the complete directory even when the user selects its SKILL.md.
/// This retains templates/scripts instead of saving only a Markdown fragment.
pub fn import_directory(path: &str) -> Result<&Path, String> {
    let source = Path::new(path);
    if source.is_dir() {
        Ok(source)
    } else if source.is_file() && source.file_name().is_some_and(|name| name == "SKILL.md") {
        source.parent().ok_or_else(|| "技能文件没有所属目录".into())
    } else {
        Err("请选择包含 SKILL.md 的技能目录或 SKILL.md 文件；压缩包请先解压".into())
    }
}

pub async fn execute(client: &RpcClient, operation: Operation) -> Result<Outcome, String> {
    match operation {
        Operation::List => {
            let list: List = client.call("skill.list", json!({})).await?;
            Ok(Outcome::List(list.skills))
        }
        Operation::Read(name) => {
            let detail: Detail = client.call("skill.read", json!({"name":name})).await?;
            let origin = format!(
                "{}\r\n{}\r\n配套文件：{}",
                detail.meta.description,
                detail.skill_dir.as_deref().unwrap_or("内置技能"),
                detail.files.join("、")
            );
            Ok(Outcome::Draft {
                content: editable(&render_skill_md(&detail.meta, &detail.body))?,
                origin,
            })
        }
        Operation::Save(content) => {
            parse_skill_md(&content).map_err(|error| error.to_string())?;
            let saved: Saved = client
                .call("skill.save", json!({"content":content,"force":false}))
                .await?;
            if saved.scope != "user" || saved.name.is_empty() || saved.path.is_empty() {
                return Err("daemon 未确认技能已保存到用户技能库".into());
            }
            Ok(Outcome::Saved(saved))
        }
        Operation::Import(path) => {
            let directory = import_directory(&path)?;
            #[derive(Deserialize)]
            struct Imported {
                imported: Vec<SkillMeta>,
                skills: Vec<Skill>,
            }
            let imported: Imported = client
                .call("skill.import", json!({"path":directory}))
                .await?;
            if imported.imported.is_empty() {
                return Err("daemon 未确认导入任何技能".into());
            }
            if imported.imported.iter().any(|meta| {
                !imported
                    .skills
                    .iter()
                    .any(|skill| skill.meta.name == meta.name)
            }) {
                return Err("daemon 已复制技能，但刷新后的技能库中未找到导入项".into());
            }
            Ok(Outcome::Imported {
                imported: imported.imported,
                skills: imported.skills,
            })
        }
        Operation::Distill(session) => {
            let content = distill(client, &session).await?;
            Ok(Outcome::Draft {
                content: editable(&content)?,
                origin: format!("从会话 {session} 总结的草稿；检查后点击“保存到 miniQ”"),
            })
        }
        Operation::Enable(name, enabled) => {
            let response: Value = client
                .call("skill.setEnabled", json!({"name":name,"enabled":enabled}))
                .await?;
            if response["name"] != name || response["enabled"] != enabled {
                return Err("daemon 未确认技能启用状态".into());
            }
            Ok(Outcome::Enabled)
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Job {
    id: String,
    session_id: String,
    state: String,
    result: Option<Value>,
    error: Option<String>,
}
async fn distill(client: &RpcClient, session: &str) -> Result<String, String> {
    let mut job: Job = client
        .call("skill.distill", json!({"sessionId":session}))
        .await?;
    tokio::time::timeout(Duration::from_secs(130), async {
        let id = job.id.clone();
        loop {
            if job.id != id || job.session_id != session {
                return Err("技能总结任务与原会话不匹配".into());
            }
            match job.state.as_str() {
                "completed" => {
                    let result = job.result.ok_or("总结任务未返回结果")?;
                    if result["skipped"] == true {
                        return Err(result["reason"]
                            .as_str()
                            .unwrap_or("本次会话没有可复用的技能")
                            .into());
                    }
                    let content = result["content"].as_str().ok_or("总结任务未返回技能正文")?;
                    parse_skill_md(content).map_err(|error| error.to_string())?;
                    return Ok(content.to_owned());
                }
                "failed" | "cancelled" => {
                    return Err(job.error.unwrap_or_else(|| "技能总结未完成".into()))
                }
                "running" => {}
                _ => return Err(format!("未知的技能任务状态：{}", job.state)),
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
            job = client
                .call("skill.job.get", json!({"jobId":id,"sessionId":session}))
                .await?;
        }
    })
    .await
    .map_err(|_| "技能总结等待超时，可稍后重试".to_string())?
}

#[cfg(test)]
#[path = "skill_tests.rs"]
mod tests;
