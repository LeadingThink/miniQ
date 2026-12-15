use crate::interaction::{Resolution, ResolutionOutcome};
use crate::rpc::{HistoryPage, RpcClient, SendOutcome, SessionSummary};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::{mpsc, Arc};
use tokio::{runtime::Handle, sync::mpsc as async_channel};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestKind {
    Open,
    Older,
    Send,
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    pub generation: u64,
    pub id: u64,
    pub kind: RequestKind,
}

pub enum Command {
    Refresh(u64),
    Manage(crate::sessions::Operation),
    ReadApproval {
        generation: u64,
        session_id: String,
    },
    SetRestrictedApproval {
        session_id: String,
        enabled: bool,
    },
    Open {
        request: Request,
        session_id: String,
    },
    Older {
        request: Request,
        session_id: String,
        before: Value,
    },
    Send {
        request: Request,
        session_id: String,
        text: String,
        attachments: Vec<String>,
        attachment_ids: Vec<u64>,
    },
    Cancel {
        request: Request,
        session_id: String,
    },
    Resolve {
        token: Resolution,
        session_id: String,
        answer: String,
    },
    Create(String),
}

impl Command {
    fn request(&self) -> Option<Request> {
        match self {
            Self::Open { request, .. }
            | Self::Older { request, .. }
            | Self::Send { request, .. }
            | Self::Cancel { request, .. } => Some(*request),
            _ => None,
        }
    }
}

pub enum Notice {
    Sessions(u64, Vec<SessionSummary>),
    ApprovalMode(u64, Option<String>),
    RestrictedApprovalSaved {
        session_id: String,
        enabled: bool,
        result: Result<(), String>,
    },
    Managed {
        operation: crate::sessions::Operation,
        result: Result<(), String>,
    },
    History {
        request: Request,
        session_id: String,
        page: HistoryPage,
        older: bool,
    },
    Event(Value),
    Sent {
        request: Request,
        session_id: String,
        text: String,
        attachment_ids: Vec<u64>,
        outcome: SendOutcome,
    },
    Cancelled {
        request: Request,
        session_id: String,
        cancelled: bool,
    },
    Resolved {
        token: Resolution,
        session_id: String,
        result: Result<ResolutionOutcome, String>,
    },
    Created(String),
    Error {
        request: Option<Request>,
        error: String,
    },
    Disconnected,
}

pub struct Bridge {
    pub commands: async_channel::UnboundedSender<Command>,
    pub notices: mpsc::Receiver<Notice>,
    task: tokio::task::JoinHandle<()>,
}

// workspace.open and session.create both return the entity itself, not a wrapper.
#[derive(Deserialize)]
struct CreatedEntity {
    id: String,
}

impl Drop for Bridge {
    fn drop(&mut self) {
        self.task.abort();
    }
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
        let mut jobs = tokio::task::JoinSet::new();
        loop {
            let command = tokio::select! {
                command = receive.recv() => match command { Some(command) => command, None => break },
                _ = jobs.join_next(), if !jobs.is_empty() => continue,
            };
            let client = client.clone();
            let notify = notify.clone();
            jobs.spawn(async move {
                let request = command.request();
                if let Err(error) = execute(&client, &notify, command).await {
                    let _ = notify.send(Notice::Error { request, error });
                }
            });
        }
    });
    let bridge = Bridge {
        commands,
        notices,
        task,
    };
    let _ = bridge.commands.send(Command::Refresh(0));
    bridge
}

async fn execute(
    client: &RpcClient,
    notify: &mpsc::Sender<Notice>,
    command: Command,
) -> Result<(), String> {
    match command {
        Command::Refresh(generation) => {
            let list = client.list_sessions().await?;
            let _ = notify.send(Notice::Sessions(generation, list.sessions));
        }
        Command::ReadApproval {
            generation,
            session_id,
        } => {
            let reply = client
                .call::<Value>("session.approval.get", json!({"sessionId": session_id}))
                .await;
            let mode = reply
                .ok()
                .and_then(|value| value["effective"].as_str().map(str::to_owned));
            let _ = notify.send(Notice::ApprovalMode(generation, mode));
        }
        Command::SetRestrictedApproval {
            session_id,
            enabled,
        } => {
            let mode = if enabled {
                "restrictedAuto"
            } else {
                "alwaysAsk"
            };
            let result = client
                .call::<Value>(
                    "session.approval.update",
                    json!({"sessionId": session_id, "mode": mode}),
                )
                .await
                .and_then(|reply| {
                    if reply["mode"] == mode && reply["effective"] == mode {
                        Ok(())
                    } else {
                        Err("后台未确认审批模式".into())
                    }
                });
            let _ = notify.send(Notice::RestrictedApprovalSaved {
                session_id,
                enabled,
                result,
            });
        }
        Command::Manage(operation) => {
            use crate::sessions::{validate, Change};
            let result = async {
                let (method, params) = match &operation.change {
                    Change::Rename(title) => {
                        if crate::sessions::title(title)? != *title {
                            return Err("会话标题未规范化".into());
                        }
                        (
                            "session.rename",
                            json!({"sessionId":operation.session_id,"title":title}),
                        )
                    }
                    Change::Delete => ("session.delete", json!({"sessionId":operation.session_id})),
                };
                let response: Value = client.call(method, params).await?;
                validate(&operation, &response)
            }
            .await;
            let _ = notify.send(Notice::Managed { operation, result });
        }
        Command::Open {
            request,
            session_id,
        } => {
            let page: HistoryPage = client
                .call(
                    "session.open",
                    json!({
                        "sessionId": session_id, "limit": 100, "includePayloads": true
                    }),
                )
                .await?;
            let _ = notify.send(Notice::History {
                request,
                session_id,
                page,
                older: false,
            });
        }
        Command::Older {
            request,
            session_id,
            before,
        } => {
            let page: HistoryPage = client.call("session.history", json!({
                "sessionId": session_id, "before": before, "limit": 100, "includePayloads": true
            })).await?;
            let _ = notify.send(Notice::History {
                request,
                session_id,
                page,
                older: true,
            });
        }
        Command::Send {
            request,
            session_id,
            text,
            attachments,
            attachment_ids,
        } => {
            let outcome = client
                .send_message(&session_id, &text, &attachments)
                .await?;
            let _ = notify.send(Notice::Sent {
                request,
                session_id,
                text,
                attachment_ids,
                outcome,
            });
        }
        Command::Cancel {
            request,
            session_id,
        } => {
            let response: Value = client
                .call("session.cancel", json!({"sessionId":session_id}))
                .await?;
            let cancelled = response["cancelled"]
                .as_bool()
                .ok_or("session.cancel 响应缺少 cancelled")?;
            let _ = notify.send(Notice::Cancelled {
                request,
                session_id,
                cancelled,
            });
        }
        Command::Resolve {
            token,
            session_id,
            answer,
        } => {
            let result =
                crate::interaction_rpc::resolve(client, &session_id, &token.key, &answer).await;
            let _ = notify.send(Notice::Resolved {
                token,
                session_id,
                result,
            });
        }
        Command::Create(path) => {
            let workspace: CreatedEntity =
                client.call("workspace.open", json!({"path": path})).await?;
            let session: CreatedEntity = client
                .call("session.create", json!({"workspaceId": workspace.id}))
                .await?;
            let _ = notify.send(Notice::Created(session.id));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "controller_interaction_tests.rs"]
mod interaction_tests;

#[cfg(test)]
#[path = "attachment_rpc_tests.rs"]
mod attachment_tests;

#[cfg(test)]
#[path = "session_rpc_tests.rs"]
mod session_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entity_response_uses_top_level_id() {
        let workspace: CreatedEntity =
            serde_json::from_value(json!({"id":"workspace-a", "path":"C:/project"})).unwrap();
        assert_eq!(workspace.id, "workspace-a");
        assert!(
            serde_json::from_value::<CreatedEntity>(json!({"workspace":{"id":"workspace-a"}}))
                .is_err()
        );
    }

    #[test]
    fn queued_commands_keep_original_session_and_cursor() {
        let mut active = String::from("session-a");
        let mut cursor = json!({"sequence":12});
        let send_request = Request {
            generation: 1,
            id: 2,
            kind: RequestKind::Send,
        };
        let older_request = Request {
            generation: 1,
            id: 3,
            kind: RequestKind::Older,
        };
        let send = Command::Send {
            request: send_request,
            session_id: active.clone(),
            text: "hello".into(),
            attachments: vec![],
            attachment_ids: vec![],
        };
        let older = Command::Older {
            request: older_request,
            session_id: active.clone(),
            before: cursor.clone(),
        };
        active = "session-b".into();
        cursor = json!({"sequence":99});
        match send {
            Command::Send {
                request,
                session_id,
                text,
                ..
            } => {
                assert_eq!(request, send_request);
                assert_eq!(session_id, "session-a");
                assert_eq!(text, "hello");
            }
            _ => panic!("expected Send"),
        }
        match older {
            Command::Older {
                request,
                session_id,
                before,
            } => {
                assert_eq!(request, older_request);
                assert_eq!(session_id, "session-a");
                assert_eq!(before, json!({"sequence":12}));
            }
            _ => panic!("expected Older"),
        }
        assert_eq!(active, "session-b");
        assert_eq!(cursor, json!({"sequence":99}));
    }
}
