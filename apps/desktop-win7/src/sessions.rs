//! Native-host session metadata, independent of navigation/history generations.
use crate::{interaction::SessionInteraction, rpc::SessionSummary};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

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
    !sending
        && !preparing
        && matches!(interaction.status.as_str(), "" | "idle" | "failed")
        && interaction.pending.is_empty()
        && interaction.queue.is_empty()
}
impl Sessions {
    pub fn alive(&self, id: &str) -> bool {
        !self.deleted.contains(id)
    }
    pub fn refresh(&mut self) -> u64 {
        self.list_generation += 1;
        self.list_generation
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
        list.retain(|s| s.id != id);
        if self.pending.as_ref().is_some_and(|p| p.session_id == id) {
            if let Some(operation) = self.pending.take() {
                self.observed.remove(&operation.attempt);
            }
        }
        self.refresh(); // Every outstanding list predates this deletion.
    }
    pub fn list(
        &self,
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
