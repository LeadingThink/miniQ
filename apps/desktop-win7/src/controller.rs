use crate::rpc::{HistoryPage, RpcClient, SessionSummary};
use serde_json::{json, Value};
use std::sync::{mpsc, Arc};
use serde::Deserialize;
use tokio::{runtime::Handle, sync::mpsc as async_channel};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestKind { Open, Older, Send }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    pub generation: u64,
    pub id: u64,
    pub kind: RequestKind,
}

pub enum Command {
    Refresh,
    Open { request: Request, session_id: String },
    Older { request: Request, session_id: String, before: Value },
    Send { request: Request, session_id: String, text: String },
    Create(String),
}

impl Command {
    fn request(&self) -> Option<Request> {
        match self {
            Self::Open { request, .. } | Self::Older { request, .. } | Self::Send { request, .. } => Some(*request),
            _ => None,
        }
    }
}

pub enum Notice {
    Sessions(Vec<SessionSummary>),
    History { request: Request, session_id: String, page: HistoryPage, older: bool },
    Event(Value),
    Sent { request: Request, session_id: String, text: String },
    Created(String),
    Error { request: Option<Request>, error: String },
    Disconnected,
}

pub struct Bridge {
    pub commands: async_channel::UnboundedSender<Command>,
    pub notices: mpsc::Receiver<Notice>,
    task: tokio::task::JoinHandle<()>,
}

// workspace.open and session.create both return the entity itself, not a wrapper.
#[derive(Deserialize)]
struct CreatedEntity { id: String }

impl Drop for Bridge {
    fn drop(&mut self) { self.task.abort(); }
}

pub fn start(client: RpcClient, runtime: &Handle) -> Bridge {
    let (commands, mut receive) = async_channel::unbounded_channel::<Command>();
    let (notify, notices) = mpsc::channel();
    let task = runtime.spawn(async move {
        let client = Arc::new(client);
        let disconnected = notify.clone();
        client.on_disconnect(Arc::new(move || { let _ = disconnected.send(Notice::Disconnected); }));
        let events = notify.clone();
        client.on_event(Arc::new(move |event| { let _ = events.send(Notice::Event(event)); })).await;
        while let Some(command) = receive.recv().await {
            let request = command.request();
            let result: Result<(), String> = async {
                match command {
                    Command::Refresh => {
                        let list = client.list_sessions().await?;
                        let _ = notify.send(Notice::Sessions(list.sessions));
                    }
                    Command::Open { request, session_id } => {
                        let page: HistoryPage = client.call("session.open", json!({
                            "sessionId": session_id, "limit": 100, "includePayloads": true
                        })).await?;
                        let _ = notify.send(Notice::History { request, session_id, page, older: false });
                    }
                    Command::Older { request, session_id, before } => {
                        let page: HistoryPage = client.call("session.history", json!({
                            "sessionId": session_id, "before": before,
                            "limit": 100, "includePayloads": true
                        })).await?;
                        let _ = notify.send(Notice::History { request, session_id, page, older: true });
                    }
                    Command::Send { request, session_id, text } => {
                        client.send_message(&session_id, &text).await?;
                        let _ = notify.send(Notice::Sent { request, session_id, text });
                    }
                    Command::Create(path) => {
                        let workspace: CreatedEntity = client.call("workspace.open", json!({"path": path})).await?;
                        let session: CreatedEntity = client.call("session.create", json!({"workspaceId": workspace.id})).await?;
                        let _ = notify.send(Notice::Created(session.id));
                    }
                }
                Ok(())
            }.await;
            if let Err(error) = result { let _ = notify.send(Notice::Error { request, error }); }
        }
    });
    let bridge = Bridge { commands, notices, task };
    let _ = bridge.commands.send(Command::Refresh);
    bridge
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entity_response_uses_top_level_id() {
        let workspace: CreatedEntity = serde_json::from_value(json!({"id":"workspace-a", "path":"C:/project"})).unwrap();
        assert_eq!(workspace.id, "workspace-a");
        assert!(serde_json::from_value::<CreatedEntity>(json!({"workspace":{"id":"workspace-a"}})).is_err());
    }

    #[test]
    fn queued_commands_keep_original_session_and_cursor() {
        let mut active = String::from("session-a");
        let mut cursor = json!({"sequence":12});
        let send_request = Request { generation: 1, id: 2, kind: RequestKind::Send };
        let older_request = Request { generation: 1, id: 3, kind: RequestKind::Older };
        let send = Command::Send { request: send_request, session_id: active.clone(), text: "hello".into() };
        let older = Command::Older { request: older_request, session_id: active.clone(), before: cursor.clone() };
        active = "session-b".into();
        cursor = json!({"sequence":99});
        match send {
            Command::Send { request, session_id, text } => { assert_eq!(request, send_request); assert_eq!(session_id, "session-a"); assert_eq!(text, "hello"); }
            _ => panic!("expected Send"),
        }
        match older {
            Command::Older { request, session_id, before } => { assert_eq!(request, older_request); assert_eq!(session_id, "session-a"); assert_eq!(before, json!({"sequence":12})); }
            _ => panic!("expected Older"),
        }
        assert_eq!(active, "session-b");
        assert_eq!(cursor, json!({"sequence":99}));
    }
}