use super::*;
use serde_json::json;

#[test]
fn request_has_jsonrpc_version() {
    let value = serde_json::to_value(Request {
        jsonrpc: "2.0",
        id: 1,
        method: "session.list",
        params: json!({}),
    })
    .unwrap();
    assert_eq!(
        value,
        json!({"jsonrpc": "2.0", "id": 1, "method": "session.list", "params": {}})
    );
}

#[test]
fn response_distinguishes_null_from_missing_result() {
    assert_eq!(
        response_result(&json!({"jsonrpc":"2.0", "id":1, "result":null})).unwrap(),
        Value::Null
    );
    assert!(response_result(&json!({"jsonrpc":"2.0", "id":1})).is_err());
    assert!(response_result(&json!({"jsonrpc":"1.0", "result":true})).is_err());
    assert!(response_result(&json!({"jsonrpc":"2.0", "result":true, "error":null})).is_err());
    let error =
        response_result(&json!({"jsonrpc":"2.0", "error":{"code":-32601,"message":"missing"}}))
            .unwrap_err();
    assert_eq!(error.message, "missing");
}

#[test]
fn cancelled_call_removes_pending_sender() {
    let state = Arc::new(StateMutex::new(Pending::default()));
    let (sender, mut receiver) = oneshot::channel();
    state.lock().unwrap().calls.insert(1, sender);
    drop(PendingCall {
        state: state.clone(),
        id: 1,
    });
    assert!(state.lock().unwrap().calls.is_empty());
    assert!(matches!(
        receiver.try_recv(),
        Err(oneshot::error::TryRecvError::Closed)
    ));
}

#[test]
fn disconnect_drains_pending_and_marks_connection_closed() {
    let state = Arc::new(StateMutex::new(Pending::default()));
    let notifications = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let received = notifications.clone();
    state
        .lock()
        .unwrap()
        .disconnect_handlers
        .push(Arc::new(move || {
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
    let endpoint = LocalDaemonEndpoint {
        port: listener.local_addr().unwrap().port(),
        token: "local-test-token".into(),
    };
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
                    socket
                        .send(Message::Text(response.to_string().into()))
                        .await
                        .unwrap();
                }
                Ok(Message::Close(_)) | Err(_) => break,
                Ok(_) => {}
            }
        }
    });
    let client = timeout(TEST_TIMEOUT, RpcClient::connect(&endpoint))
        .await
        .unwrap()
        .unwrap();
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
        timeout(
            TEST_TIMEOUT,
            client.call::<Value>("test.echo", first.clone())
        )
        .await
        .unwrap()
        .unwrap(),
        first
    );

    drop(client);
    assert_eq!(notifications.load(Ordering::SeqCst), 0);
    assert!(!pending.lock().unwrap().closed);
    assert!(!reader.is_finished());
    let second = json!({"message": "after clone drop"});
    assert_eq!(
        timeout(
            TEST_TIMEOUT,
            remaining.call::<Value>("test.echo", second.clone())
        )
        .await
        .unwrap()
        .unwrap(),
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
    timeout(TEST_TIMEOUT, server)
        .await
        .expect("server must observe the socket closing")
        .unwrap();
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
        let client = RpcClient {
            connection: connection.upgrade().unwrap(),
        };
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
    timeout(TEST_TIMEOUT, completion)
        .await
        .expect("reentrant disconnect registration must not deadlock")
        .unwrap();
    closer.join().unwrap();
    assert_eq!(notifications.load(Ordering::SeqCst), 1);
    drop(client);
    timeout(TEST_TIMEOUT, server)
        .await
        .expect("server must observe the socket closing")
        .unwrap();
    assert_eq!(notifications.load(Ordering::SeqCst), 1);
}
