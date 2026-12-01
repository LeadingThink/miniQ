use super::super::{layout, settings};
use crate::{
    model_settings::{ApiProtocol, ModelSettings},
    rpc::RpcClient,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::mpsc;
use tokio::{runtime::Handle, task::JoinHandle};

/// session.modelGet deliberately returns no provider URL or credentials.
#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct Effective {
    model: String,
    api_protocol: ApiProtocol,
    reasoning_effort: Option<String>,
}

#[derive(Deserialize)]
struct SessionResponse {
    effective: Option<Effective>,
}

#[derive(Debug)]
struct Slot<T> {
    generation: u64,
    value: Option<T>,
    loading: bool,
    failed: bool,
}

impl<T> Default for Slot<T> {
    fn default() -> Self {
        Self { generation: 0, value: None, loading: false, failed: false }
    }
}

impl<T> Slot<T> {
    fn begin(&mut self) -> u64 {
        self.generation += 1;
        self.value = None;
        self.loading = true;
        self.failed = false;
        self.generation
    }

    fn finish(&mut self, generation: u64, result: Result<Option<T>, ()>) -> bool {
        if generation != self.generation || !self.loading {
            return false;
        }
        self.loading = false;
        self.failed = result.is_err();
        self.value = result.ok().flatten();
        true
    }
}

#[derive(Default)]
struct Status {
    defaults: Slot<ModelSettings>,
    effective: Slot<Effective>,
    session_id: Option<String>,
    prompted: bool,
}

impl Status {
    fn finish_session(&mut self, generation: u64, session_id: &str, result: Result<Option<Effective>, ()>) {
        if self.session_id.as_deref() == Some(session_id) {
            self.effective.finish(generation, result);
        }
    }

    fn loading(&self) -> bool {
        self.defaults.loading || (self.session_id.is_some() && self.effective.loading)
    }

    fn failed(&self) -> bool {
        self.defaults.failed || (self.session_id.is_some() && self.effective.failed)
    }

    fn model(&self) -> Option<&str> {
        if self.session_id.is_some() {
            self.effective.value.as_ref().map(|value| value.model.as_str())
        } else {
            self.defaults.value.as_ref().map(|value| value.model.as_str())
        }
    }

    fn ready(&self) -> bool {
        !self.loading()
            && !self.failed()
            && self
                .defaults
                .value
                .as_ref()
                .zip(self.model())
                .is_some_and(|(provider, model)| layout::provider_ready(&provider.base_url, model))
    }

    fn should_prompt(&mut self) -> bool {
        if self.prompted || self.loading() || self.failed() || self.ready() {
            return false;
        }
        self.prompted = true;
        true
    }

    fn label(&self) -> String {
        if self.loading() {
            "正在读取模型设置…".into()
        } else if self.failed() {
            "模型设置读取失败 · 请刷新或打开设置重试".into()
        } else if let Some(model) = self.model().filter(|model| !model.trim().is_empty()) {
            let prefix = if self.session_id.is_some() { "当前模型" } else { "默认模型" };
            format!("{prefix}：{model}")
        } else {
            "尚未配置模型 · 请打开模型设置".into()
        }
    }
}

enum Reply {
    Defaults { generation: u64, result: Result<ModelSettings, ()> },
    Session { generation: u64, session_id: String, result: Result<Option<Effective>, ()> },
}

#[derive(Debug, PartialEq, Eq)]
enum RefreshScope {
    All,
    Session,
    OtherSession,
}

fn event_scope(event: &Value, session_id: Option<&str>) -> Option<RefreshScope> {
    match event["type"].as_str()? {
        "global_model_settings_changed" | "workspace_model_settings_changed" => Some(RefreshScope::All),
        "model_settings_changed" => Some(if session_id.is_some() && event["sessionId"].as_str() == session_id {
            RefreshScope::Session
        } else {
            RefreshScope::OtherSession
        }),
        _ => None,
    }
}

pub(super) struct SettingsSnapshot {
    client: RpcClient,
    runtime: Handle,
    sender: mpsc::Sender<Reply>,
    receiver: mpsc::Receiver<Reply>,
    defaults_task: Option<JoinHandle<()>>,
    session_task: Option<JoinHandle<()>>,
    cache: Option<ModelSettings>,
    status: Status,
}

impl SettingsSnapshot {
    pub(super) fn start(client: RpcClient, runtime: &Handle) -> Self {
        let (sender, receiver) = mpsc::channel();
        let mut snapshot = Self {
            client,
            runtime: runtime.clone(),
            sender,
            receiver,
            defaults_task: None,
            session_task: None,
            cache: settings::current_status(),
            status: Status::default(),
        };
        snapshot.refresh();
        snapshot
    }

    /// Only explicit refresh, model events and cache transitions start RPCs.
    pub(super) fn refresh(&mut self) {
        cancel(&mut self.defaults_task);
        let generation = self.status.defaults.begin();
        let client = self.client.clone();
        let sender = self.sender.clone();
        self.defaults_task = Some(self.runtime.spawn(async move {
            let result =
                client.call::<Value>("settings.get", json!({})).await.and_then(ModelSettings::from_get).map_err(|_| ());
            let _ = sender.send(Reply::Defaults { generation, result });
        }));
        self.refresh_session();
    }

    pub(super) fn open(&mut self, session_id: Option<String>) {
        self.status.session_id = session_id;
        self.refresh_session();
    }

    fn refresh_session(&mut self) {
        cancel(&mut self.session_task);
        let generation = self.status.effective.begin();
        let Some(session_id) = self.status.session_id.clone() else {
            self.status.effective.finish(generation, Ok(None));
            return;
        };
        let client = self.client.clone();
        let sender = self.sender.clone();
        self.session_task = Some(self.runtime.spawn(async move {
            let result = client
                .call::<Value>("session.modelGet", json!({"sessionId": session_id}))
                .await
                .map_err(|_| ())
                .and_then(|value| serde_json::from_value::<SessionResponse>(value).map_err(|_| ()))
                .map(|response| response.effective);
            let _ = sender.send(Reply::Session { generation, session_id, result });
        }));
    }

    /// Must run before the window's session filter and history-loading queue.
    pub(super) fn event(&mut self, event: &Value) -> bool {
        match event_scope(event, self.status.session_id.as_deref()) {
            Some(RefreshScope::All) => self.refresh(),
            Some(RefreshScope::Session) => self.refresh_session(),
            Some(RefreshScope::OtherSession) => {}
            None => return false,
        }
        true
    }

    pub(super) fn poll(&mut self) {
        let cache = settings::current_status();
        if cache != self.cache {
            self.cache = cache;
            // Cache is merely an invalidation signal: never substitute it for
            // either daemon read, even when a startup probe is still pending.
            self.refresh();
        }
        while let Ok(reply) = self.receiver.try_recv() {
            match reply {
                Reply::Defaults { generation, result } => {
                    self.status.defaults.finish(generation, result.map(Some));
                }
                Reply::Session { generation, session_id, result } => {
                    self.status.finish_session(generation, &session_id, result);
                }
            }
        }
    }

    pub(super) fn ready(&self) -> bool {
        self.status.ready()
    }

    pub(super) fn should_prompt(&mut self) -> bool {
        self.status.should_prompt()
    }

    pub(super) fn label(&self) -> String {
        self.status.label()
    }
}

fn cancel(task: &mut Option<JoinHandle<()>>) {
    if let Some(task) = task.take() {
        task.abort();
    }
}

impl Drop for SettingsSnapshot {
    fn drop(&mut self) {
        cancel(&mut self.defaults_task);
        cancel(&mut self.session_task);
    }
}

#[cfg(test)]
mod tests {
    use super::super::Requests;
    use super::*;
    use crate::controller::RequestKind;

    #[test]
    fn returning_to_session_rejects_old_generation() {
        let mut requests = Requests { generation: 1, ..Default::default() };
        let first_a = requests.begin(RequestKind::Open);
        requests.generation = 2;
        let b = requests.begin(RequestKind::Open);
        requests.generation = 3;
        let current_a = requests.begin(RequestKind::Open);
        assert!(!requests.finish(first_a));
        assert!(!requests.finish(b));
        assert_eq!(requests.open, Some(current_a));
        assert!(requests.finish(current_a));
        assert!(!requests.finish(current_a));
    }

    #[test]
    fn stale_request_cannot_finish_new_or_unrelated_operation() {
        let mut requests = Requests::default();
        let old_send = requests.begin(RequestKind::Send);
        let send = requests.begin(RequestKind::Send);
        let open = requests.begin(RequestKind::Open);
        let older = requests.begin(RequestKind::Older);
        assert!(!requests.finish(old_send));
        assert!(requests.finish(older));
        assert_eq!(requests.send, Some(send));
        assert_eq!(requests.open, Some(open));
        requests.disconnected = true;
        assert!(!requests.finish(send));
        assert!(!requests.finish(open));
    }

    #[test]
    fn model_events_are_classified_before_session_filter() {
        for kind in ["global_model_settings_changed", "workspace_model_settings_changed"] {
            assert_eq!(event_scope(&json!({"type":kind}), Some("a")), Some(RefreshScope::All));
        }
        let event = json!({"type":"model_settings_changed", "sessionId":"a"});
        assert_eq!(event_scope(&event, Some("a")), Some(RefreshScope::Session));
        assert_eq!(event_scope(&event, Some("b")), Some(RefreshScope::OtherSession));
        assert_eq!(event_scope(&event, None), Some(RefreshScope::OtherSession));
        assert_eq!(event_scope(&json!({"type":"assistant_delta"}), Some("a")), None);
    }

    fn provider(model: &str) -> ModelSettings {
        ModelSettings { base_url: "https://api.test/v1".into(), model: model.into(), ..Default::default() }
    }

    fn effective(model: &str) -> Effective {
        Effective { model: model.into(), api_protocol: ApiProtocol::Responses, reasoning_effort: Some("high".into()) }
    }

    fn configured() -> Status {
        let mut state = Status::default();
        let generation = state.defaults.begin();
        state.defaults.finish(generation, Ok(Some(provider("default"))));
        state
    }

    #[test]
    fn session_uses_actual_effective_not_provider_or_settings_selection() {
        let mut state = configured();
        assert_eq!(state.label(), "默认模型：default");
        state.session_id = Some("a".into());
        let generation = state.effective.begin();
        assert!(!state.ready());
        assert!(!state.label().contains("default"));
        let response: SessionResponse = serde_json::from_value(json!({
            "settings": {"model": "selection"},
            "effective": {"model": "actual", "apiProtocol": "responses", "reasoningEffort": "high"}
        }))
        .unwrap();
        state.finish_session(generation, "a", Ok(response.effective));
        assert_eq!(state.label(), "当前模型：actual");
        assert!(state.ready());
    }

    #[test]
    fn returning_to_a_rejects_old_a_and_b_including_errors() {
        let mut state = configured();
        state.session_id = Some("a".into());
        let a = state.effective.begin();
        state.session_id = Some("b".into());
        let b = state.effective.begin();
        state.session_id = Some("a".into());
        let latest = state.effective.begin();
        state.finish_session(a, "a", Ok(Some(effective("old-a"))));
        state.finish_session(b, "b", Err(()));
        assert!(state.effective.loading);
        state.finish_session(latest, "a", Ok(Some(effective("new-a"))));
        state.finish_session(a, "a", Err(()));
        assert!(state.ready());
        assert_eq!(state.model(), Some("new-a"));
    }

    #[test]
    fn invalidation_rejects_queued_probe_and_effective_results() {
        let mut state = configured();
        state.session_id = Some("a".into());
        let old_default = state.defaults.begin();
        let old_session = state.effective.begin();
        let new_default = state.defaults.begin();
        let new_session = state.effective.begin();
        assert!(!state.defaults.finish(old_default, Ok(Some(provider("stale")))));
        state.finish_session(old_session, "a", Ok(Some(effective("stale"))));
        assert!(!state.ready());
        state.defaults.finish(new_default, Ok(Some(provider("latest"))));
        assert!(!state.ready());
        state.finish_session(new_session, "a", Ok(Some(effective("actual-latest"))));
        assert!(state.ready());
        assert_eq!(state.model(), Some("actual-latest"));
    }

    #[test]
    fn refresh_recovers_external_configuration_after_missing_or_failed_probe() {
        let mut state = Status::default();
        let first = state.defaults.begin();
        state.defaults.finish(first, Ok(Some(ModelSettings::default())));
        assert!(!state.ready());
        assert!(state.should_prompt());
        assert!(!state.should_prompt());
        let retry = state.defaults.begin();
        assert!(!state.should_prompt());
        state.defaults.finish(retry, Err(()));
        assert!(!state.ready());
        assert!(!state.should_prompt());
        let latest = state.defaults.begin();
        state.defaults.finish(latest, Ok(Some(provider("external"))));
        assert!(state.ready());
        assert_eq!(state.label(), "默认模型：external");
    }

    #[test]
    fn missing_null_or_failed_effective_never_falls_back_to_default() {
        let mut state = configured();
        state.session_id = Some("a".into());
        for result in [Ok(None), Err(()), Ok(Some(effective("")))] {
            let generation = state.effective.begin();
            state.finish_session(generation, "a", result);
            assert!(!state.ready());
            assert!(!state.label().contains("default"));
        }
        assert!(serde_json::from_value::<SessionResponse>(json!({"effective": {"model": "m"}})).is_err());
    }

    #[test]
    fn effective_model_does_not_depend_on_global_default_model() {
        let mut state = configured();
        state.defaults.value.as_mut().unwrap().model.clear();
        state.session_id = Some("a".into());
        let generation = state.effective.begin();
        state.finish_session(generation, "a", Ok(Some(effective("session-only"))));
        assert!(state.ready());
        state.defaults.value.as_mut().unwrap().base_url.clear();
        assert!(!state.ready());
    }
}
