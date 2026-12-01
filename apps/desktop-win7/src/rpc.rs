use crate::connection::LocalDaemonEndpoint;
use futures_util::{stream::{SplitSink, SplitStream}, SinkExt, StreamExt};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use std::{collections::HashMap, sync::{Arc, Mutex as StateMutex}, time::Duration};
use tokio::{net::TcpStream, sync::{oneshot, Mutex}, time::timeout};
use tokio_tungstenite::{connect_async, tungstenite::Message, MaybeTlsStream, WebSocketStream};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;
type Writer = SplitSink<Socket, Message>;
type Reader = SplitStream<Socket>;

#[derive(Debug, Serialize)]
struct Request<'a> {
    jsonrpc: &'static str,
    id: u64,
    method: &'a str,
    params: Value,
}

#[derive(Debug, Deserialize)]
pub struct RpcError {
    pub code: Option<Value>,
    pub message: String,
}

pub type EventHandler = Arc<dyn Fn(Value) + Send + Sync>;

#[derive(Default)]
struct Pending {
    closed: bool,
    next_id: u64,
    calls: HashMap<u64, oneshot::Sender<Result<Value, RpcError>>>,
    disconnect_handlers: Vec<Arc<dyn Fn() + Send + Sync>>,
}

impl Pending {
    fn close(&mut self) {
        if self.closed { return; }
        self.closed = true;
        for (_, sender) in self.calls.drain() {
            let _ = sender.send(Err(RpcError {
                code: None,
                message: "daemon 连接已关闭".into(),
            }));
        }
        for handler in self.disconnect_handlers.drain(..) { handler(); }
    }
}

struct PendingCall {
    state: Arc<StateMutex<Pending>>,
    id: u64,
}

struct ReaderLifetime(Arc<StateMutex<Pending>>);

impl Drop for ReaderLifetime {
    fn drop(&mut self) { self.0.lock().unwrap().close(); }
}

impl Drop for PendingCall {
    fn drop(&mut self) {
        self.state.lock().unwrap().calls.remove(&self.id);
    }
}

fn response_result(value: &Value) -> Result<Value, RpcError> {
    if value["jsonrpc"] != "2.0" {
        return Err(RpcError { code: None, message: "无效的 JSON-RPC 版本".into() });
    }
    match (value.get("result"), value.get("error")) {
        (Some(result), None) => Ok(result.clone()),
        (None, Some(error)) => serde_json::from_value(error.clone()).map_or_else(
            |_| Err(RpcError { code: None, message: "无效的 JSON-RPC 错误响应".into() }),
            Err,
        ),
        _ => Err(RpcError { code: None, message: "无效的 JSON-RPC 响应".into() }),
    }
}

/// Minimal local client for the Win7 native UI. It deliberately exposes typed
/// convenience methods only for the core chat/file workflow.
pub struct RpcClient {
    writer: Arc<Mutex<Writer>>,
    pending: Arc<StateMutex<Pending>>,
    events: Arc<Mutex<Vec<EventHandler>>>,
    reader: tokio::task::JoinHandle<()>,
}

impl Drop for RpcClient {
    fn drop(&mut self) {
        self.pending.lock().unwrap().close();
        self.reader.abort();
    }
}

impl RpcClient {
    pub async fn connect(endpoint: &LocalDaemonEndpoint) -> Result<Self, String> {
        let (socket, _) = connect_async(endpoint.websocket_url())
            .await
            .map_err(|error| format!("连接 miniQ daemon 失败: {error}"))?;
        let (writer, reader) = socket.split();
        let writer = Arc::new(Mutex::new(writer));
        let pending = Arc::new(StateMutex::new(Pending::default()));
        let events = Arc::new(Mutex::new(Vec::new()));
        let reader = Self::start_reader(reader, writer.clone(), pending.clone(), events.clone());
        Ok(Self { writer, pending, events, reader })
    }

    fn start_reader(
        mut reader: Reader,
        writer: Arc<Mutex<Writer>>,
        pending: Arc<StateMutex<Pending>>,
        events: Arc<Mutex<Vec<EventHandler>>>,
    ) -> tokio::task::JoinHandle<()> {
        tokio::spawn(async move {
            let _lifetime = ReaderLifetime(pending.clone());
            loop {
                let text = match reader.next().await {
                    Some(Ok(Message::Text(text))) => text,
                    Some(Ok(Message::Ping(payload))) => {
                        if timeout(Duration::from_secs(60), async {
                            writer.lock().await.send(Message::Pong(payload)).await
                        }).await.map_or(true, |result| result.is_err()) { break; }
                        continue;
                    }
                    Some(Ok(Message::Pong(_))) => continue,
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                    Some(Ok(_)) => continue,
                };
                let value: Value = match serde_json::from_str(&text) { Ok(value) => value, Err(_) => continue };
                if value.get("id").is_none() {
                    let handlers = events.lock().await.clone();
                    for handler in handlers { handler(value.clone()); }
                    continue;
                }
                let Some(id) = value["id"].as_u64() else { continue };
                let sender = pending.lock().unwrap().calls.remove(&id);
                if let Some(sender) = sender {
                    let _ = sender.send(response_result(&value));
                }
            }
        })
    }

    pub async fn call<T: DeserializeOwned>(&self, method: &str, params: Value) -> Result<T, String> {
        let (sender, receiver) = oneshot::channel();
        let request_id = {
            let mut pending = self.pending.lock().unwrap();
            if pending.closed { return Err("daemon 连接已关闭".into()); }
            if pending.next_id >= i64::MAX as u64 { return Err("JSON-RPC 请求编号已耗尽".into()); }
            pending.next_id += 1;
            let id = pending.next_id;
            pending.calls.insert(id, sender);
            id
        };
        let _pending_call = PendingCall { state: self.pending.clone(), id: request_id };
        let request = serde_json::to_string(&Request { jsonrpc: "2.0", id: request_id, method, params })
            .map_err(|error| error.to_string())?;
        // Include writer contention and socket I/O in the request deadline.
        let result = timeout(Duration::from_secs(60), async {
            if let Err(error) = self.writer.lock().await.send(Message::Text(request.into())).await {
                self.pending.lock().unwrap().close();
                self.reader.abort();
                return Err(error.to_string());
            }
            receiver.await
            .map_err(|_| "daemon 连接已关闭".to_string())?
            .map_err(|error| error.message)
        }).await.map_err(|_| "JSON-RPC 请求超时".to_string())??;
        serde_json::from_value(result).map_err(|error| format!("解析 {method} 响应失败: {error}"))
    }

    pub async fn on_event(&self, handler: EventHandler) { self.events.lock().await.push(handler); }

    pub fn on_disconnect(&self, handler: Arc<dyn Fn() + Send + Sync>) {
        let mut pending = self.pending.lock().unwrap();
        if pending.closed { drop(pending); handler(); }
        else { pending.disconnect_handlers.push(handler); }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct SessionSummary {
    pub id: String,
    pub title: Option<String>,
    pub status: Option<String>,
    #[serde(rename = "workspaceId")]
    pub workspace_id: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SessionList { pub sessions: Vec<SessionSummary> }

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryPage {
    pub messages: Vec<Value>,
    pub next_cursor: Option<Value>,
    #[serde(default)]
    pub streaming_text: String,
    #[serde(default)]
    pub event_cursor: Option<Value>,
}

impl RpcClient {
    pub async fn list_sessions(&self) -> Result<SessionList, String> { self.call("session.list", Value::Object(Default::default())).await }
    pub async fn send_message(&self, session_id: &str, message: &str) -> Result<Value, String> {
        self.call(
            "session.sendMessage",
            serde_json::json!({
                "sessionId": session_id,
                "message": { "role": "user", "content": message }
            }),
        ).await
    }
    pub async fn list_files(&self, session_id: &str, path: &str) -> Result<Value, String> { self.call("file.list", serde_json::json!({"sessionId": session_id, "path": path})).await }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn request_has_jsonrpc_version() {
        let value = serde_json::to_value(Request {
            jsonrpc: "2.0", id: 1, method: "session.list", params: json!({}),
        }).unwrap();
        assert_eq!(value, json!({"jsonrpc": "2.0", "id": 1, "method": "session.list", "params": {}}));
    }

    #[test]
    fn response_distinguishes_null_from_missing_result() {
        assert_eq!(response_result(&json!({"jsonrpc":"2.0", "id":1, "result":null})).unwrap(), Value::Null);
        assert!(response_result(&json!({"jsonrpc":"2.0", "id":1})).is_err());
        assert!(response_result(&json!({"jsonrpc":"1.0", "result":true})).is_err());
        assert!(response_result(&json!({"jsonrpc":"2.0", "result":true, "error":null})).is_err());
        let error = response_result(&json!({"jsonrpc":"2.0", "error":{"code":-32601,"message":"missing"}})).unwrap_err();
        assert_eq!(error.message, "missing");
    }

    #[test]
    fn cancelled_call_removes_pending_sender() {
        let state = Arc::new(StateMutex::new(Pending::default()));
        let (sender, mut receiver) = oneshot::channel();
        state.lock().unwrap().calls.insert(1, sender);
        drop(PendingCall { state: state.clone(), id: 1 });
        assert!(state.lock().unwrap().calls.is_empty());
        assert!(matches!(receiver.try_recv(), Err(oneshot::error::TryRecvError::Closed)));
    }

    #[test]
    fn disconnect_drains_pending_and_marks_connection_closed() {
        let mut state = Pending::default();
        let notifications = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let received = notifications.clone();
        state.disconnect_handlers.push(Arc::new(move || {
            received.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }));
        let (sender, mut receiver) = oneshot::channel();
        state.calls.insert(1, sender);
        state.close();
        assert!(state.closed);
        assert!(state.calls.is_empty());
        assert!(receiver.try_recv().unwrap().is_err());
        state.close();
        assert_eq!(notifications.load(std::sync::atomic::Ordering::SeqCst), 1);
    }
}