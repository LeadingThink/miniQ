//! Session-scoped interaction and delivery state, independent of Win32.
use crate::rpc::{HistoryPage, SendOutcome};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub question: bool,
    pub id: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    pub key: Key,
    pub data: Value,
    pub submitting: bool,
    pub error: Option<String>,
}

impl Pending {
    pub fn approval(data: Value) -> Option<Self> {
        Some(Self {
            key: Key {
                question: false,
                id: data["approval"]["id"].as_str()?.into(),
            },
            data,
            submitting: false,
            error: None,
        })
    }
    pub fn question(data: Value) -> Option<Self> {
        Some(Self {
            key: Key {
                question: true,
                id: data["id"].as_str()?.into(),
            },
            data,
            submitting: false,
            error: None,
        })
    }
    pub fn title(&self) -> String {
        if self.key.question {
            format!(
                "需要回答：{}",
                self.data["header"]
                    .as_str()
                    .or_else(|| self.data["prompt"].as_str())
                    .unwrap_or("智能助手提出的问题")
            )
        } else {
            format!("需要确认：{}", self.tool_label())
        }
    }
    pub fn details(&self) -> String {
        let summary = if self.key.question {
            self.question_summary()
        } else {
            self.approval_summary()
        };
        let details = match &self.error {
            Some(error) => format!("提交失败：\n{error}\n\n{summary}"),
            None => summary,
        };
        details.replace("\r\n", "\n").replace('\n', "\r\n")
    }
    fn tool_label(&self) -> String {
        let name = self.data["toolName"].as_str().unwrap_or("未知操作");
        if self.data["approval"]["reason"].as_str() == Some("document_statistics") {
            return "统计 Word 文档内容".into();
        }
        match name {
            "web_fetch" => "访问并读取网页".into(),
            "web_search" => "搜索互联网".into(),
            "shell" | "shell_run" => "运行系统命令".into(),
            "file_read" => "读取文件".into(),
            "file_write" => "写入文件".into(),
            "file_edit" | "apply_patch" => "修改文件".into(),
            "browser" | "browser_open" => "操作浏览器".into(),
            "computer" | "computer_use" => "操作电脑界面".into(),
            _ => format!("执行工具操作（{name}）"),
        }
    }
    fn approval_summary(&self) -> String {
        let approval = &self.data["approval"];
        let risk = match approval["riskLevel"].as_str().unwrap_or("") {
            "low" => "低",
            "medium" => "中",
            "high" => "高",
            "blocked" => "已阻止",
            _ => "未说明",
        };
        let reason = match approval["reason"].as_str().unwrap_or("") {
            "document_statistics" => "打开 Word 文档并统计页数、字数、段落和表格数量",
            "network_access" => "需要访问网络",
            "filesystem_write" => "需要写入文件",
            "process_execution" => "需要运行程序或命令",
            "interactive_process" => "需要运行交互式程序",
            "shell_command" => "需要在工作区运行系统命令",
            "computer_control" => "需要操作电脑界面",
            "" => "未提供原因",
            reason => reason,
        };
        let mut lines = vec![
            "需要你的确认".into(),
            format!("智能助手想要：{}", self.tool_label()),
            format!("风险等级：{risk}"),
            format!("请求原因：{reason}"),
        ];
        if matches!(self.data["toolName"].as_str(), Some("shell" | "shell_run")) {
            if approval["reason"].as_str() == Some("document_statistics") {
                lines.push("操作内容：读取工作区内的 Word 文档并生成统计结果".into());
            } else {
                lines.push("操作内容：在工作区运行系统命令（具体命令已隐藏）".into());
            }
        } else if let Some(input) = self.data.get("input").filter(|value| !value.is_null()) {
            lines.push("操作内容：".into());
            lines.extend(readable_value(input, 1));
        }
        lines.push("请选择“允许本次操作”或“不允许”。允许仅对这一次请求有效。".into());
        lines.join("\n")
    }
    fn question_summary(&self) -> String {
        let prompt = self.data["prompt"]
            .as_str()
            .or_else(|| self.data["header"].as_str())
            .unwrap_or("智能助手需要你补充信息");
        let mode = if self.data["multiSelect"] == true {
            "可选择多项，也可在下方补充文字"
        } else {
            "请选择一项，或在下方输入自己的答案"
        };
        let mut lines = vec![
            "需要你的回答".into(),
            format!("问题：{prompt}"),
            format!("回答方式：{mode}"),
        ];
        let descriptions = &self.data["optionDescriptions"];
        let options = self.options();
        if !options.is_empty() {
            lines.push("可选答案：".into());
            for option in options {
                let description = descriptions[&option].as_str().unwrap_or("");
                lines.push(if description.is_empty() {
                    format!("  - {option}")
                } else {
                    format!("  - {option}：{description}")
                });
            }
        }
        if let Some(default) = self.data["default"].as_str() {
            lines.push(format!("建议答案：{default}"));
        }
        lines.push("选择或填写后，请点击“提交上述答案”。".into());
        lines.join("\n")
    }
    pub fn options(&self) -> Vec<String> {
        self.data["options"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    }
    pub fn answer(&self, selected: &[usize], text: &str) -> Result<String, String> {
        let options = self.options();
        if self.data["multiSelect"] != true && selected.len() > 1 {
            return Err("此问题只能选择一项；也可输入自定义答案".into());
        }
        let mut parts = Vec::new();
        for &index in selected {
            parts.push(options.get(index).ok_or("选项已变化，请重新选择")?.clone());
        }
        if !text.trim().is_empty() {
            parts.push(text.trim().to_owned());
        }
        if parts.is_empty() {
            return Err("请选择选项或输入答案".into());
        }
        Ok(parts.join("\n"))
    }
}

fn readable_value(value: &Value, depth: usize) -> Vec<String> {
    let indent = "  ".repeat(depth);
    match value {
        Value::Null => vec![format!("{indent}未提供")],
        Value::Bool(value) => vec![format!("{indent}{}", if *value { "是" } else { "否" })],
        Value::Number(value) => vec![format!("{indent}{value}")],
        Value::String(value) => vec![format!("{indent}{value}")],
        Value::Array(values) => values
            .iter()
            .flat_map(|value| readable_value(value, depth))
            .collect(),
        Value::Object(values) => values
            .iter()
            .flat_map(|(key, value)| {
                if matches!(value, Value::Array(_) | Value::Object(_)) {
                    let mut lines = vec![format!("{indent}{}：", field_label(key))];
                    lines.extend(readable_value(value, depth + 1));
                    lines
                } else {
                    let rendered = readable_value(value, 0).join("");
                    vec![format!("{indent}{}：{rendered}", field_label(key))]
                }
            })
            .collect(),
    }
}

fn field_label(key: &str) -> &str {
    match key {
        "url" => "网址",
        "prompt" => "要求",
        "command" => "命令",
        "path" | "filePath" => "文件路径",
        "query" => "搜索内容",
        "method" => "请求方式",
        "body" => "提交内容",
        "content" => "内容",
        _ => key,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolution {
    pub generation: u64,
    pub attempt: u64,
    pub key: Key,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResolutionOutcome {
    Applied,
    /// The refreshed snapshot no longer offers this request; no decision is inferred.
    Unavailable,
}

pub fn resolve_params(key: &Key, answer: &str) -> Result<(&'static str, Value), String> {
    if key.question {
        if answer.trim().is_empty() {
            return Err("答案不能为空".into());
        }
        Ok((
            "question.resolve",
            json!({"questionId":key.id,"answer":answer}),
        ))
    } else {
        if !matches!(answer, "approve" | "reject") {
            return Err("仅支持允许一次或拒绝".into());
        }
        Ok((
            "approval.resolve",
            json!({"approvalId":key.id,"decision":answer}),
        ))
    }
}

#[derive(Default)]
pub struct SessionInteraction {
    pub generation: u64,
    pub pending: Vec<Pending>,
    pub queue: Vec<Value>,
    pub status: String,
    pub feedback: String,
    pub revision: u64,
    resolved: HashSet<Key>,
    attempts: HashMap<Key, u64>,
    next_attempt: u64,
    queue_sequence: u64,
    send_sequence: u64,
    terminal_feedback: bool,
    send_terminal_seen: bool,
}

impl SessionInteraction {
    pub fn reset(&mut self, generation: u64) {
        *self = Self {
            generation,
            revision: self.revision + 1,
            ..Self::default()
        };
    }
    fn add(&mut self, pending: Option<Pending>) {
        if let Some(pending) = pending {
            if !self.resolved.contains(&pending.key)
                && !self.pending.iter().any(|old| old.key == pending.key)
            {
                self.pending.push(pending);
            }
        }
    }
    pub fn restore(&mut self, page: &HistoryPage) {
        self.pending.clear();
        self.resolved.clear();
        for approval in &page.approvals {
            self.add(Pending::approval(approval.clone()));
        }
        for question in &page.questions {
            self.add(Pending::question(question.clone()));
        }
        self.queue = page.queue.clone();
        self.status = page.session["status"].as_str().unwrap_or("idle").into();
        self.feedback.clear();
        self.terminal_feedback = false;
        self.revision += 1;
    }
    pub fn event(&mut self, event: &Value) -> bool {
        match event["type"].as_str().unwrap_or("") {
            "approval_requested" => self.add(Pending::approval(event.clone())),
            "question_requested" => self.add(Pending::question(event["question"].clone())),
            "approval_resolved" => self.remove(Key {
                question: false,
                id: event["approval"]["id"].as_str().unwrap_or("").into(),
            }),
            "question_resolved" => self.remove(Key {
                question: true,
                id: event["questionId"].as_str().unwrap_or("").into(),
            }),
            "queue_changed" => {
                self.queue = event["queue"].as_array().cloned().unwrap_or_default();
                self.queue_sequence += 1;
                if self.queue.is_empty() && !self.terminal_feedback && self.status != "failed" {
                    self.feedback.clear();
                }
            }
            "session_status_changed" => {
                let status = event["status"].as_str().unwrap_or("");
                if status == "running" && self.terminal_feedback {
                    self.feedback.clear();
                    self.terminal_feedback = false;
                }
                self.status = status.into();
            }
            "turn_failed" => {
                self.end_turn();
                self.status = "failed".into();
                self.feedback = format!("执行失败：{}", event["error"]);
            }
            "turn_completed" => {
                self.end_turn();
                self.status = "idle".into();
                self.feedback = "已完成".into();
            }
            _ => return false,
        }
        self.revision += 1;
        true
    }
    fn end_turn(&mut self) {
        self.send_terminal_seen = true;
        // The daemon emits terminal events before admitting the next queued
        // turn, but cancellation does not emit individual resolved events.
        // Clear synchronously at this cursor, never in a delayed RPC callback
        // which could erase requests from the following turn.
        for key in self
            .pending
            .iter()
            .map(|p| p.key.clone())
            .collect::<Vec<_>>()
        {
            self.remove(key);
        }
        self.terminal_feedback = true;
    }
    fn remove(&mut self, key: Key) {
        self.pending.retain(|pending| pending.key != key);
        self.attempts.remove(&key);
        self.resolved.insert(key);
    }
    pub fn begin(&mut self, generation: u64, key: &Key) -> Option<Resolution> {
        if generation != self.generation {
            return None;
        }
        let pending = self
            .pending
            .iter_mut()
            .find(|p| &p.key == key && !p.submitting)?;
        self.next_attempt += 1;
        pending.submitting = true;
        pending.error = None;
        self.attempts.insert(key.clone(), self.next_attempt);
        self.revision += 1;
        Some(Resolution {
            generation,
            attempt: self.next_attempt,
            key: key.clone(),
        })
    }
    pub fn finish(&mut self, token: &Resolution, result: Result<ResolutionOutcome, String>) {
        if token.generation != self.generation
            || self.attempts.get(&token.key) != Some(&token.attempt)
        {
            return;
        }
        match result {
            Ok(outcome) => {
                self.remove(token.key.clone());
                if outcome == ResolutionOutcome::Unavailable {
                    self.feedback =
                        "该请求已失效或已处理，已移除；如需继续，请重新发起任务。".into();
                }
            }
            Err(error) => {
                self.attempts.remove(&token.key);
                if let Some(pending) = self.pending.iter_mut().find(|p| p.key == token.key) {
                    pending.submitting = false;
                    pending.error = Some(error);
                }
            }
        }
        self.revision += 1;
    }
    pub fn begin_send(&mut self) {
        self.send_sequence = self.queue_sequence;
        self.send_terminal_seen = false;
    }
    pub fn sent(&mut self, outcome: &SendOutcome) {
        if matches!(outcome, SendOutcome::Message(_))
            && !self.send_terminal_seen
            && matches!(self.status.as_str(), "idle" | "failed" | "")
        {
            self.status = "running".into();
        }
        // A queue_changed notification may have already drained this very item.
        // Never resurrect it from an older RPC response.
        if let SendOutcome::Queued(item) = outcome {
            if self.send_sequence == self.queue_sequence
                && !self.queue.iter().any(|q| q["id"] == item["id"])
            {
                self.queue.push(item.clone());
            }
            if !self.terminal_feedback && self.status != "failed" {
                self.feedback = if self.queue.iter().any(|q| q["id"] == item["id"]) {
                    "消息已排队，等待当前任务结束；开始执行后将在对话中显示".into()
                } else {
                    "消息已受理，队列已更新；执行中的消息见对话".into()
                };
            }
        }
        self.revision += 1;
    }
    pub fn summary(&self) -> String {
        let status = match self.status.as_str() {
            "running" => "执行中",
            "waiting_approval" => "等待授权",
            "failed" => "执行失败",
            "cancelling" => "正在停止",
            _ => "就绪",
        };
        let waiting = if self.pending.is_empty() {
            ""
        } else {
            " · 等待审批/回答"
        };
        format!(
            "{status}{waiting} · 待处理 {} · 队列 {} {}",
            self.pending.len(),
            self.queue.len(),
            self.feedback
        )
    }
}

#[cfg(test)]
#[path = "interaction_tests.rs"]
mod tests;
