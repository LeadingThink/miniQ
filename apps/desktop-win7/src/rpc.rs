use crate::connection::LocalDaemonEndpoint;
use futures_util::{
    stream::{SplitSink, SplitStream},
    SinkExt, StreamExt,
};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex as StateMutex},
    time::Duration,
};
use tokio::{
    net::TcpStream,
    sync::{oneshot, Mutex},
    time::timeout,
};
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
    fn close(state: &Arc<StateMutex<Self>>) {
        let (calls, handlers) = {
            let mut pending = state.lock().unwrap();
            if pending.closed {
                return;
            }
            pending.closed = true;
            (std::mem::take(&mut pending.calls), std::mem::take(&mut pending.disconnect_handlers))
        };
        for (_, sender) in calls {
            let _ = sender.send(Err(RpcError { code: None, message: "daemon 连接已关闭".into() }));
        }
        for handler in handlers {
            handler();
        }
    }
}

struct PendingCall {
    state: Arc<StateMutex<Pending>>,
    id: u64,
}

struct ReaderLifetime(Arc<StateMutex<Pending>>);

impl Drop for ReaderLifetime {
    fn drop(&mut self) {
        Pending::close(&self.0);
    }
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
        (None, Some(error)) => serde_json::from_value(error.clone())
            .map_or_else(|_| Err(RpcError { code: None, message: "无效的 JSON-RPC 错误响应".into() }), Err),
        _ => Err(RpcError { code: None, message: "无效的 JSON-RPC 响应".into() }),
    }
}

/// Minimal local client for the Win7 native UI. It deliberately exposes typed
/// convenience methods only for the core chat/file workflow.
#[derive(Clone)]
pub struct RpcClient {
    connection: Arc<Connection>,
}

struct Connection {
    writer: Arc<Mutex<Writer>>,
    pending: Arc<StateMutex<Pending>>,
    events: Arc<Mutex<Vec<EventHandler>>>,
    reader: tokio::task::JoinHandle<()>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        Pending::close(&self.pending);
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
        Ok(Self { connection: Arc::new(Connection { writer, pending, events, reader }) })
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
                        })
                        .await
                        .map_or(true, |result| result.is_err())
                        {
                            break;
                        }
                        continue;
                    }
                    Some(Ok(Message::Pong(_))) => continue,
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => break,
                    Some(Ok(_)) => continue,
                };
                let value: Value = match serde_json::from_str(&text) {
                    Ok(value) => value,
                    Err(_) => continue,
                };
                if value.get("id").is_none() {
                    let handlers = events.lock().await.clone();
                    for handler in handlers {
                        handler(value.clone());
                    }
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
            let mut pending = self.connection.pending.lock().unwrap();
            if pending.closed {
                return Err("daemon 连接已关闭".into());
            }
            if pending.next_id >= i64::MAX as u64 {
                return Err("JSON-RPC 请求编号已耗尽".into());
            }
            pending.next_id += 1;
            let id = pending.next_id;
            pending.calls.insert(id, sender);
            id
        };
        let _pending_call = PendingCall { state: self.connection.pending.clone(), id: request_id };
        let request = serde_json::to_string(&Request { jsonrpc: "2.0", id: request_id, method, params })
            .map_err(|error| error.to_string())?;
        // Include writer contention and socket I/O in the request deadline.
        let result = timeout(Duration::from_secs(60), async {
            if let Err(error) = self.connection.writer.lock().await.send(Message::Text(request.into())).await {
                Pending::close(&self.connection.pending);
                self.connection.reader.abort();
                return Err(error.to_string());
            }
            receiver.await.map_err(|_| "daemon 连接已关闭".to_string())?.map_err(|error| error.message)
        })
        .await
        .map_err(|_| "JSON-RPC 请求超时".to_string())??;
        serde_json::from_value(result).map_err(|error| format!("解析 {method} 响应失败: {error}"))
    }

    pub async fn on_event(&self, handler: EventHandler) {
        self.connection.events.lock().await.push(handler);
    }

    pub fn on_disconnect(&self, handler: Arc<dyn Fn() + Send + Sync>) {
        let mut pending = self.connection.pending.lock().unwrap();
        if pending.closed {
            drop(pending);
            handler();
        } else {
            pending.disconnect_handlers.push(handler);
        }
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
pub struct SessionList {
    pub sessions: Vec<SessionSummary>,
}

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
    pub async fn list_sessions(&self) -> Result<SessionList, String> {
        self.call("session.list", Value::Object(Default::default())).await
    }
    pub async fn send_message(&self, session_id: &str, message: &str) -> Result<Value, String> {
        self.call(
            "session.sendMessage",
            serde_json::json!({
                "sessionId": session_id,
                "message": { "role": "user", "content": message }
            }),
        )
        .await
    }
    pub async fn list_files(&self, session_id: &str, path: &str) -> Result<Value, String> {
        self.call("file.list", serde_json::json!({"sessionId": session_id, "path": path})).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn request_has_jsonrpc_version() {
        let value =
            serde_json::to_value(Request { jsonrpc: "2.0", id: 1, method: "session.list", params: json!({}) }).unwrap();
        assert_eq!(value, json!({"jsonrpc": "2.0", "id": 1, "method": "session.list", "params": {}}));
    }

    #[test]
    fn response_distinguishes_null_from_missing_result() {
        assert_eq!(response_result(&json!({"jsonrpc":"2.0", "id":1, "result":null})).unwrap(), Value::Null);
        assert!(response_result(&json!({"jsonrpc":"2.0", "id":1})).is_err());
        assert!(response_result(&json!({"jsonrpc":"1.0", "result":true})).is_err());
        assert!(response_result(&json!({"jsonrpc":"2.0", "result":true, "error":null})).is_err());
        let error =
            response_result(&json!({"jsonrpc":"2.0", "error":{"code":-32601,"message":"missing"}})).unwrap_err();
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
        let state = Arc::new(StateMutex::new(Pending::default()));
        let notifications = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let received = notifications.clone();
        state.lock().unwrap().disconnect_handlers.push(Arc::new(move || {
            received.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }));
        let (sender, mut receiver) = oneshot::channel();
        state.lock().unwrap().calls.insert(1, sender);
        Pending::close(&state);
        {
            let pending = state.lock().unwrap();
            assert!(pending.closed);
            assert!(pending.calls.is_empty());
            assert!(pending.disconnect_handlers.is_empty());
        }
        assert!(receiver.try_recv().unwrap().is_err());
        Pending::close(&state);
        assert_eq!(notifications.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    const TEST_TIMEOUT: Duration = Duration::from_secs(5);

    async fn local_echo_client() -> (RpcClient, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint =
            LocalDaemonEndpoint { port: listener.local_addr().unwrap().port(), token: "local-test-token".into() };
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            while let Some(message) = socket.next().await {
                match message {
                    Ok(Message::Text(text)) => {
                        let request: Value = serde_json::from_str(&text).unwrap();
                        assert_eq!(request["jsonrpc"], "2.0");
                        assert_eq!(request["method"], "test.echo");
                        let response = json!({
                            "jsonrpc": "2.0", "id": request["id"], "result": request["params"]
                        });
                        socket.send(Message::Text(response.to_string().into())).await.unwrap();
                    }
                    Ok(Message::Close(_)) | Err(_) => break,
                    Ok(_) => {}
                }
            }
        });
        let client = timeout(TEST_TIMEOUT, RpcClient::connect(&endpoint)).await.unwrap().unwrap();
        (client, server)
    }

    #[tokio::test]
    async fn clones_share_socket_until_last_drop_stops_reader_and_disconnects_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let (client, server) = local_echo_client().await;
        let notifications = Arc::new(AtomicUsize::new(0));
        let received = notifications.clone();
        client.on_disconnect(Arc::new(move || {
            received.fetch_add(1, Ordering::SeqCst);
        }));
        let remaining = client.clone();
        assert!(Arc::ptr_eq(&client.connection, &remaining.connection));
        let pending = client.connection.pending.clone();
        let reader = client.connection.reader.abort_handle();
        let writer = Arc::downgrade(&client.connection.writer);
        let connection = Arc::downgrade(&client.connection);
        let first = json!({"message": "before clone drop"});
        assert_eq!(
            timeout(TEST_TIMEOUT, client.call::<Value>("test.echo", first.clone())).await.unwrap().unwrap(),
            first
        );

        drop(client);
        assert_eq!(notifications.load(Ordering::SeqCst), 0);
        assert!(!pending.lock().unwrap().closed);
        assert!(!reader.is_finished());
        let second = json!({"message": "after clone drop"});
        assert_eq!(
            timeout(TEST_TIMEOUT, remaining.call::<Value>("test.echo", second.clone())).await.unwrap().unwrap(),
            second
        );

        drop(remaining);
        assert!(connection.upgrade().is_none());
        assert!(pending.lock().unwrap().closed);
        assert_eq!(notifications.load(Ordering::SeqCst), 1);
        timeout(TEST_TIMEOUT, async {
            while !reader.is_finished() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("reader task must stop after the last client is dropped");
        assert!(writer.upgrade().is_none());
        timeout(TEST_TIMEOUT, server).await.expect("server must observe the socket closing").unwrap();
        Pending::close(&pending);
        assert_eq!(notifications.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn disconnect_callback_can_register_another_disconnect_handler() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let (client, server) = local_echo_client().await;
        let connection = Arc::downgrade(&client.connection);
        let notifications = Arc::new(AtomicUsize::new(0));
        let received = notifications.clone();
        client.on_disconnect(Arc::new(move || {
            let client = RpcClient { connection: connection.upgrade().unwrap() };
            let received = received.clone();
            client.on_disconnect(Arc::new(move || {
                received.fetch_add(1, Ordering::SeqCst);
            }));
            Pending::close(&client.connection.pending);
        }));
        let state = client.connection.pending.clone();
        let (finished, completion) = oneshot::channel();
        // A separate OS thread keeps a synchronous mutex regression from blocking the timeout runtime.
        let closer = std::thread::spawn(move || {
            Pending::close(&state);
            let _ = finished.send(());
        });
        timeout(TEST_TIMEOUT, completion).await.expect("reentrant disconnect registration must not deadlock").unwrap();
        closer.join().unwrap();
        assert_eq!(notifications.load(Ordering::SeqCst), 1);
        drop(client);
        timeout(TEST_TIMEOUT, server).await.expect("server must observe the socket closing").unwrap();
        assert_eq!(notifications.load(Ordering::SeqCst), 1);
    }
}
