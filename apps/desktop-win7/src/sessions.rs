//! Native-host session metadata, independent of navigation/history generations.
use crate::{interaction::SessionInteraction, rpc::SessionSummary};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Attention {
    Waiting,
    Approval,
    Question,
    Clear,
}

impl Attention {
    fn snapshot(status: Option<&str>) -> Self {
        if status == Some("waiting_approval") {
            Self::Waiting
        } else {
            Self::Clear
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Rename(String),
    Delete,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Operation {
    pub attempt: u64,
    pub session_id: String,
    pub change: Change,
}
#[derive(Default)]
pub struct Sessions {
    pub pending: Option<Operation>,
    pub list_generation: u64,
    next_attempt: u64,
    deleted: HashSet<String>,
    titles: HashMap<String, String>,
    attention: HashMap<String, Attention>,
    attention_since_refresh: HashSet<String>,
    approval_notices: HashSet<String>,
    observed: HashSet<u64>,
    pub drafts: HashMap<String, String>,
    pub errors: HashMap<String, String>,
}
pub fn title(text: &str) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() || text.contains('\0') {
        return Err("标题不能为空或包含 NUL".into());
    }
    Ok(text.to_owned())
}
pub fn can_delete(interaction: &SessionInteraction, sending: bool, preparing: bool) -> bool {
    !sending && !preparing && !matches!(interaction.status.as_str(), "running" | "cancelling")
}
impl Sessions {
    pub fn alive(&self, id: &str) -> bool {
        !self.deleted.contains(id)
    }
    pub fn refresh(&mut self) -> u64 {
        self.list_generation += 1;
        self.attention_since_refresh.clear();
        self.list_generation
    }

    /// Track lifecycle state before the UI filters events by the open session.
    pub fn attention_event(&mut self, event: &Value) -> bool {
        let Some(id) = event["sessionId"].as_str().filter(|id| self.alive(id)) else {
            return false;
        };
        let old = self.attention.get(id).copied().unwrap_or(Attention::Clear);
        let next = match event["type"].as_str() {
            Some("session_status_changed") if event["status"] == "waiting_approval" => {
                if old == Attention::Clear {
                    Attention::Waiting
                } else {
                    old
                }
            }
            Some("session_status_changed") if event["status"].is_string() => Attention::Clear,
            Some("approval_requested") if event["approval"]["id"].is_string() => {
                Attention::Approval
            }
            Some("question_requested") if event["question"]["id"].is_string() => {
                Attention::Question
            }
            Some("approval_resolved")
                if matches!(old, Attention::Approval | Attention::Waiting) =>
            {
                Attention::Clear
            }
            Some("question_resolved")
                if matches!(old, Attention::Question | Attention::Waiting) =>
            {
                Attention::Clear
            }
            Some("turn_completed" | "turn_failed") => Attention::Clear,
            _ => return false,
        };
        self.attention_since_refresh.insert(id.into());
        if next == Attention::Clear {
            self.attention.remove(id);
        } else {
            self.attention.insert(id.into(), next);
        }
        if next != Attention::Approval {
            self.approval_notices.remove(id);
        } else if next != old {
            self.approval_notices.insert(id.into());
        }
        next != old
    }

    pub fn attention_label(&self, id: &str) -> Option<&'static str> {
        match self.attention.get(id)? {
            Attention::Waiting => Some("待处理"),
            Attention::Approval => Some("待审批"),
            Attention::Question => Some("待回答"),
            Attention::Clear => None,
        }
    }

    pub fn background_approval_notice(&mut self, active: Option<&str>) -> bool {
        std::mem::take(&mut self.approval_notices)
            .iter()
            .any(|id| Some(id.as_str()) != active)
    }
    pub fn begin(&mut self, session_id: String, change: Change) -> Result<Operation, String> {
        if self.pending.is_some() || !self.alive(&session_id) {
            return Err("会话操作尚未完成或会话已删除".into());
        }
        let change = match change {
            Change::Rename(text) => Change::Rename(title(&text)?),
            Change::Delete => Change::Delete,
        };
        self.errors.remove(&session_id);
        self.next_attempt += 1;
        let operation = Operation {
            attempt: self.next_attempt,
            session_id,
            change,
        };
        self.pending = Some(operation.clone());
        Ok(operation)
    }
    pub fn finish(&mut self, operation: &Operation) -> bool {
        if self.pending.as_ref() != Some(operation) {
            return false;
        }
        self.pending = None;
        true
    }
    pub fn renamed(&mut self, id: &str, title: String, list: &mut [SessionSummary]) {
        if !self.alive(id) {
            return;
        }
        if let Some(operation) = &self.pending {
            if operation.session_id == id {
                self.observed.insert(operation.attempt);
            }
        }
        self.titles.insert(id.into(), title.clone());
        for session in list.iter_mut().filter(|s| s.id == id) {
            session.title = Some(title.clone());
        }
    }
    pub fn observed(&mut self, operation: &Operation) -> bool {
        self.observed.remove(&operation.attempt)
    }
    pub fn delete(&mut self, id: &str, list: &mut Vec<SessionSummary>) {
        self.deleted.insert(id.into());
        self.titles.remove(id);
        self.drafts.remove(id);
        self.errors.remove(id);
        self.approval_notices.remove(id);
        list.retain(|s| s.id != id);
        if self.pending.as_ref().is_some_and(|p| p.session_id == id) {
            if let Some(operation) = self.pending.take() {
                self.observed.remove(&operation.attempt);
            }
        }
        self.attention.remove(id);
        self.attention_since_refresh.remove(id);
        self.list_generation += 1; // Every outstanding list predates this deletion.
    }
    pub fn list(
        &mut self,
        generation: u64,
        mut list: Vec<SessionSummary>,
    ) -> Option<Vec<SessionSummary>> {
        if generation != self.list_generation {
            return None;
        }
        list.retain(|s| self.alive(&s.id));
        for session in &mut list {
            if let Some(title) = self.titles.get(&session.id) {
                session.title = Some(title.clone());
            }
            if !self.attention_since_refresh.contains(&session.id) {
                if Attention::snapshot(session.status.as_deref()) == Attention::Clear {
                    self.attention.remove(&session.id);
                    self.approval_notices.remove(&session.id);
                } else {
                    self.attention
                        .entry(session.id.clone())
                        .or_insert(Attention::Waiting);
                }
            }
        }
        Some(list)
    }
}
pub fn validate(operation: &Operation, response: &Value) -> Result<(), String> {
    let valid = match &operation.change {
        Change::Rename(text) => {
            response["id"].as_str() == Some(&operation.session_id)
                && response["title"].as_str() == Some(text.as_str())
        }
        Change::Delete => response["deleted"] == true,
    };
    if valid {
        Ok(())
    } else {
        Err("daemon 返回了无效的会话操作确认；本地数据保留".into())
    }
}

#[cfg(test)]
#[path = "session_tests.rs"]
mod tests;
