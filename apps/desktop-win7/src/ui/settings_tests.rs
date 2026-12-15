use super::*;
use crate::connection::LocalDaemonEndpoint;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{net::TcpListener, sync::Semaphore, time::timeout};
use tokio_tungstenite::{
    accept_hdr_async,
    tungstenite::{
        handshake::server::{Request, Response},
        Message,
    },
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;

const DEADLINE: Duration = Duration::from_secs(5);
const INITIAL_SECRET: &str = "mock-initial-secret-never-display";
const NEW_SECRET: &str = "mock-new-secret";
const SESSION: &str = "settings-test-session";

// Every test owns this thread's native window and cache, including on panic.
struct WindowGuard;

impl WindowGuard {
    fn new() -> Self {
        assert!(WINDOW.with(Cell::get).is_null());
        IN_CALLBACK.with(|busy| busy.set(false));
        SAVED_SETTINGS.with(|cache| *cache.borrow_mut() = None);
        assert!(current_status().is_none());
        Self
    }
}

impl Drop for WindowGuard {
    fn drop(&mut self) {
        IN_CALLBACK.with(|busy| busy.set(false));
        let hwnd = WINDOW.with(Cell::get);
        if !hwnd.is_null() {
            unsafe {
                DestroyWindow(hwnd);
            }
        }
        SAVED_SETTINGS.with(|cache| *cache.borrow_mut() = None);
    }
}

struct MockServer {
    requests: Arc<Mutex<Vec<Value>>>,
    save_gate: Arc<Semaphore>,
    task: JoinHandle<()>,
}

impl Drop for MockServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn provider(model: &str) -> Value {
    json!({"provider": {
        "baseUrl": "https://mock.invalid/v1", "model": model,
        "apiProtocol": "responses", "hasApiKey": true
    }})
}

fn response_for(request: &Value, populated: bool) -> Value {
    match request["method"].as_str().unwrap() {
        "settings.get" if populated => {
            let mut initial = provider("initial-model");
            // Deliberately inject a secret to verify it is never copied to controls/cache.
            initial["provider"]["apiKey"] = json!(INITIAL_SECRET);
            initial
        }
        "settings.get" => json!({"provider": null}),
        "settings.models" => json!({"models": ["catalog-model", "other-model"]}),
        "settings.update" => {
            let mut saved = provider("saved-model");
            saved["provider"]["hasApiKey"] = json!(request["params"]["provider"]["clearApiKey"] != true);
            saved
        }
        "session.modelUpdate" => json!({"effective": {
            "model": "saved-model", "apiProtocol": "responses"
        }}),
        method => panic!("unexpected mock RPC: {method}"),
    }
}

// tungstenite's handshake callback requires its unboxed HTTP error response.
#[allow(clippy::result_large_err)]
async fn mock_client(populated: bool) -> (RpcClient, MockServer) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint =
        LocalDaemonEndpoint { port: listener.local_addr().unwrap().port(), token: "settings-local-test-token".into() };
    let requests = Arc::new(Mutex::new(Vec::new()));
    let save_gate = Arc::new(Semaphore::new(0));
    let recorded = requests.clone();
    let gate = save_gate.clone();
    let task = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let mut socket = accept_hdr_async(stream, |request: &Request, response: Response| {
            assert_eq!(request.uri().path(), "/ws");
            assert_eq!(request.uri().query(), Some("token=settings-local-test-token"));
            Ok(response)
        })
        .await
        .unwrap();
        while let Some(message) = socket.next().await {
            match message {
                Ok(Message::Text(text)) => {
                    let request: Value = serde_json::from_str(&text).unwrap();
                    assert_eq!(request["jsonrpc"], "2.0");
                    let result = response_for(&request, populated);
                    recorded.lock().unwrap().push(request.clone());
                    if request["method"] == "settings.update" {
                        gate.acquire().await.unwrap().forget();
                    }
                    socket
                        .send(Message::Text(
                            json!({
                                "jsonrpc": "2.0", "id": request["id"], "result": result
                            })
                            .to_string()
                            .into(),
                        ))
                        .await
                        .unwrap();
                }
                Ok(Message::Close(_)) | Err(_) => break,
                Ok(_) => {}
            }
        }
    });
    let server = MockServer { requests, save_gate, task };
    let client = timeout(DEADLINE, RpcClient::connect(&endpoint)).await.unwrap().unwrap();
    (client, server)
}

fn pump() {
    unsafe {
        let mut message: MSG = std::mem::zeroed();
        while PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) != 0 {
            if !route(&message) {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
}

async fn until(mut ready: impl FnMut() -> bool) {
    timeout(DEADLINE, async {
        loop {
            pump();
            if ready() {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("native settings / local RPC did not finish before deadline");
}

unsafe fn open(client: RpcClient, session: &str) -> HWND {
    show(null_mut(), client, Handle::current(), Some(session.into())).unwrap();
    let hwnd = WINDOW.with(Cell::get);
    assert!(!hwnd.is_null());
    assert_ne!(IsWindow(hwnd), 0);
    ShowWindow(hwnd, SW_HIDE);
    hwnd
}

fn child(hwnd: HWND, id: usize) -> HWND {
    let child = unsafe { GetDlgItem(hwnd, id as i32) };
    assert!(!child.is_null(), "missing native control {id}");
    child
}

fn click(hwnd: HWND, id: usize) {
    unsafe {
        SendMessageW(hwnd, WM_COMMAND, id, child(hwnd, id) as LPARAM);
    }
}

fn recorded(server: &MockServer) -> Vec<Value> {
    server.requests.lock().unwrap().clone()
}

#[tokio::test(flavor = "current_thread")]
async fn token_quota_opens_only_the_official_workbench_without_account_requests() {
    let _guard = WindowGuard::new();
    let (client, server) = mock_client(true).await;
    let hwnd = unsafe { open(client, SESSION) };
    until(|| current_status().is_some()).await;

    let label = child(hwnd, USAGE_STATUS);
    let button = child(hwnd, OPEN_USAGE);
    assert_eq!(read(child(hwnd, QUOTA_FIELDS)), QUOTA_UNAVAILABLE);
    assert_eq!(read(label), USAGE_HINT);
    assert_eq!(read(button), "打开在问工作台");
    assert_ne!(unsafe { IsWindowEnabled(button) }, 0);
    let url = "https://platform.zaiwenai.com/user";
    unsafe {
        assert!(!open_usage_command(hwnd, OPEN_USAGE, 0, |_| unreachable!()));
        assert!(open_usage_command(
            hwnd,
            OPEN_USAGE,
            button as LPARAM,
            |target| {
                assert_eq!(target, url);
                false
            }
        ));
        assert!(read(label).starts_with("无法打开浏览器"));
        assert!(read(label).ends_with(url));
        assert!(open_usage_command(
            hwnd,
            OPEN_USAGE,
            button as LPARAM,
            |_| true
        ));
    }
    assert_eq!(read(label), USAGE_HINT);
    let requests = recorded(&server);
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0]["method"], "settings.get");
    assert_eq!(requests[0]["params"], json!({}));
}

fn verify_requests(server: &MockServer) {
    let requests = recorded(server);
    let methods: Vec<_> = requests.iter().map(|request| request["method"].as_str().unwrap()).collect();
    assert_eq!(methods, ["settings.get", "settings.models", "settings.update", "session.modelUpdate"]);
    assert_eq!(requests[0]["params"], json!({}));
    assert_eq!(
        requests[1]["params"],
        json!({
            "baseUrl": "https://mock.invalid/v1", "apiKey": NEW_SECRET
        })
    );
    assert_eq!(
        requests[2]["params"],
        json!({"provider": {
            "baseUrl": "https://mock.invalid/v1", "model": "draft-model",
            "apiProtocol": "responses", "apiKey": NEW_SECRET, "clearApiKey": false
        }})
    );
    // The session must use the authoritative save response, not the draft model.
    assert_eq!(
        requests[3]["params"],
        json!({
            "sessionId": SESSION, "settings": {"model": "saved-model", "apiProtocol": "responses"}
        })
    );
}

async fn settings_round_trip(populated: bool) {
    let _window = WindowGuard::new();
    let (client, mut server) = mock_client(populated).await;
    let disposable = client.clone();
    let hwnd = unsafe { open(client.clone(), SESSION) };
    let worker = unsafe { (&*(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State)).worker.abort_handle() };
    let key = child(hwnd, KEY);
    unsafe {
        assert_eq!(open(client.clone(), "must-not-replace-session"), hwnd);
    }
    drop(disposable);
    until(|| current_status().is_some()).await;
    let initial = current_status().unwrap();
    assert_eq!(initial.has_api_key, populated);
    assert_eq!(initial.model, if populated { "initial-model" } else { "" });
    assert_eq!(read(key), "");
    let key_status = read(child(hwnd, KEY_STATUS));
    assert!(key_status.contains(if populated { "已保存密钥" } else { "未保存密钥" }));
    assert!(!key_status.contains(INITIAL_SECRET));
    assert!(!format!("{initial:?}").contains(INITIAL_SECRET));
    assert_eq!(read(child(hwnd, BASE)), initial.base_url);
    assert_eq!(read(child(hwnd, MODEL)), initial.model);
    unsafe {
        assert_ne!(IsWindowEnabled(child(hwnd, SAVE)), 0);
        assert_ne!(SetWindowTextW(child(hwnd, BASE), wide("https://mock.invalid/v1").as_ptr()), 0);
        assert_ne!(SetWindowTextW(child(hwnd, MODEL), wide("draft-model").as_ptr()), 0);
        assert_ne!(SetWindowTextW(key, wide(NEW_SECRET).as_ptr()), 0);
        crate::ui::text_edit::assert_select_all(child(hwnd, BASE));
        crate::ui::text_edit::assert_select_all(key);
        let mut info = windows_sys::Win32::UI::Controls::COMBOBOXINFO {
            cbSize: std::mem::size_of::<windows_sys::Win32::UI::Controls::COMBOBOXINFO>() as u32,
            ..Default::default()
        };
        assert_ne!(
            windows_sys::Win32::UI::Controls::GetComboBoxInfo(child(hwnd, MODEL), &mut info),
            0
        );
        crate::ui::text_edit::assert_select_all(info.hwndItem);
        SendMessageW(child(hwnd, PROTOCOL), CB_SETCURSEL, 2, 0);
    }
    click(hwnd, LOAD_MODELS);
    until(|| unsafe { SendMessageW(child(hwnd, MODEL), CB_GETCOUNT, 0, 0) == 2 }).await;
    assert_eq!(read(child(hwnd, MODEL)), "draft-model");
    unsafe {
        let length = SendMessageW(child(hwnd, MODEL), CB_GETLBTEXTLEN, 0, 0);
        assert!(length > 0);
        let mut catalog_entry = vec![0u16; length as usize + 1];
        let length = SendMessageW(child(hwnd, MODEL), CB_GETLBTEXT, 0, catalog_entry.as_mut_ptr() as LPARAM);
        assert!(length > 0);
        assert_eq!(String::from_utf16_lossy(&catalog_entry[..length as usize]), "catalog-model");
        assert_ne!(IsWindowEnabled(child(hwnd, SAVE)), 0);
        assert_ne!(PostMessageW(hwnd, WM_COMMAND, SAVE, child(hwnd, SAVE) as LPARAM), 0);
    }
    until(|| recorded(&server).iter().any(|request| request["method"] == "settings.update")).await;
    unsafe {
        assert_eq!(IsWindowEnabled(child(hwnd, SAVE)), 0);
        assert_eq!(IsWindowEnabled(key), 0);
    }
    assert_eq!(current_status(), Some(initial));
    click(hwnd, SAVE); // Busy guard must reject even a programmatic duplicate save.
    server.save_gate.add_permits(1);
    until(|| current_status().is_some_and(|settings| settings.model == "saved-model")).await;
    verify_requests(&server);
    assert_eq!(current_status(), Some(ModelSettings::from_get(provider("saved-model")).unwrap()));
    assert_eq!(read(key), "");
    assert!(read(child(hwnd, KEY_STATUS)).starts_with("已保存密钥"));
    assert!(!read(child(hwnd, KEY_STATUS)).contains(NEW_SECRET));
    assert_eq!(read(child(hwnd, MODEL)), "saved-model");
    unsafe {
        assert_ne!(IsWindowEnabled(child(hwnd, SAVE)), 0);
        SendMessageW(hwnd, WM_CLOSE, 0, 0);
    }
    until(|| WINDOW.with(Cell::get).is_null() && worker.is_finished()).await;
    unsafe {
        assert_eq!(IsWindow(hwnd), 0);
        assert_eq!(IsWindow(key), 0);
    }
    drop(client);
    timeout(DEADLINE, &mut server.task).await.expect("mock socket must close").unwrap();
}

#[tokio::test(flavor = "current_thread")]
async fn actual_controls_load_models_save_session_and_close() {
    // Reset the thread-local cache between the populated and first-run paths.
    settings_round_trip(true).await;
    settings_round_trip(false).await;
}

#[tokio::test(flavor = "current_thread")]
async fn saved_key_stays_blank_model_change_omits_key_and_clear_updates_status() {
    let _window = WindowGuard::new();
    let (client, server) = mock_client(true).await;
    let hwnd = unsafe { open(client, SESSION) };
    until(|| current_status().is_some()).await;
    let status = child(hwnd, KEY_STATUS);
    assert_eq!(read(child(hwnd, KEY)), "");
    assert!(read(status).contains("已保存密钥，同址切换模型无需重填"));
    assert!(read(status).contains("输入框空白不代表密钥未保存"));
    unsafe {
        SetWindowTextW(child(hwnd, MODEL), wide("another-model").as_ptr());
    }
    click(hwnd, SAVE);
    until(|| recorded(&server).iter().any(|request| request["method"] == "settings.update")).await;
    let requests = recorded(&server);
    let params = &requests.iter().find(|request| request["method"] == "settings.update").unwrap()["params"];
    assert_eq!(params["provider"]["model"], "another-model");
    assert!(params["provider"].get("apiKey").is_none());
    assert_eq!(params["provider"]["clearApiKey"], false);
    assert!(read(status).starts_with("已保存密钥"));
    server.save_gate.add_permits(1);
    until(|| current_status().is_some_and(|settings| settings.model == "saved-model")).await;
    assert_eq!(read(child(hwnd, KEY)), "");
    assert!(read(status).starts_with("已保存密钥"));
    unsafe {
        SendMessageW(child(hwnd, CLEAR), BM_SETCHECK, BST_CHECKED as usize, 0);
    }
    click(hwnd, CLEAR);
    // Checking deletion only stages it; the daemon still has a saved key.
    assert!(current_status().unwrap().has_api_key);
    assert!(read(status).starts_with("已保存密钥"));
    click(hwnd, SAVE);
    until(|| recorded(&server).iter().filter(|request| request["method"] == "settings.update").count() == 2).await;
    let requests = recorded(&server);
    let params = &requests.iter().rev().find(|request| request["method"] == "settings.update").unwrap()["params"];
    assert_eq!(params["provider"]["clearApiKey"], true);
    assert!(params["provider"].get("apiKey").is_none());
    assert!(read(status).starts_with("已保存密钥"));
    server.save_gate.add_permits(1);
    until(|| current_status().is_some_and(|settings| !settings.has_api_key)).await;
    assert!(read(status).starts_with("未保存密钥，请输入 API 密钥后点击“保存”"));
    assert_eq!(read(child(hwnd, KEY)), "");
    unsafe {
        assert_eq!(SendMessageW(child(hwnd, CLEAR), BM_GETCHECK, 0, 0), BST_UNCHECKED as isize);
    }
    // A fresh authoritative load must replace the last saved snapshot/status.
    click(hwnd, RETRY);
    assert!(read(status).contains("正在确认"));
    until(|| current_status().is_some_and(|settings| settings.model == "initial-model")).await;
    assert!(read(status).starts_with("已保存密钥"));
    assert_eq!(read(child(hwnd, KEY)), "");
    assert!(!read(status).contains(INITIAL_SECRET));
}

#[tokio::test(flavor = "current_thread")]
async fn model_catalog_supports_native_wheel_and_scrollbar_navigation() {
    use crate::platform::PlatformCapabilities;
    use windows_sys::Win32::UI::Controls::{GetComboBoxInfo, COMBOBOXINFO};

    let _window = WindowGuard::new();
    let (client, _server) = mock_client(false).await;
    let hwnd = unsafe { open(client, SESSION) };
    until(|| current_status().is_some()).await;
    unsafe {
        let model = child(hwnd, MODEL);
        for index in 0..80 {
            let name = wide(&format!("model-{index:02}"));
            assert_eq!(SendMessageW(model, CB_ADDSTRING, 0, name.as_ptr() as LPARAM), index);
        }
        ShowWindow(hwnd, SW_SHOW);
        SendMessageW(model, CB_SHOWDROPDOWN, 1, 0);
        let mut info: COMBOBOXINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<COMBOBOXINFO>() as u32;
        assert_ne!(GetComboBoxInfo(model, &mut info), 0);
        let list = info.hwndList;
        assert_ne!(GetWindowLongW(list, GWL_STYLE) as u32 & WS_VSCROLL, 0);
        let initial = SendMessageW(list, LB_GETTOPINDEX, 0, 0);
        // A full wheel detent, sent to the actual dropped native list.
        let down = ((-120i16 as u16 as usize) << 16) as WPARAM;
        SendMessageW(list, WM_MOUSEWHEEL, down, 0);
        assert!(SendMessageW(list, LB_GETTOPINDEX, 0, 0) > initial);
        SendMessageW(list, WM_VSCROLL, SB_BOTTOM as WPARAM, 0);
        assert!(SendMessageW(list, LB_GETTOPINDEX, 0, 0) > 40);
        SendMessageW(model, CB_SETCURSEL, 79, 0);
        SendMessageW(model, CB_SHOWDROPDOWN, 0, 0);
        assert_eq!(read(model), "model-79");
        // Editing remains available independently of catalog navigation.
        SetWindowTextW(model, wide("manual-model").as_ptr());
        assert_eq!(read(model), "manual-model");
    }
    assert_eq!(
        serde_json::to_value(PlatformCapabilities::unprovisioned()).unwrap(),
        json!({"browserEngine": "unavailable", "screenCapture": false,
            "pointerInput": false, "keyboardInput": false,
            "toastNotifications": false, "autoUpdate": false})
    );
}

#[tokio::test(flavor = "current_thread")]
async fn callback_and_window_guards_close_without_leaking_native_state() {
    let (client, mut server) = mock_client(false).await;
    for _ in 0..2 {
        let guard = WindowGuard::new();
        let hwnd = unsafe { open(client.clone(), SESSION) };
        let key = child(hwnd, KEY);
        let worker = unsafe { (&*(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State)).worker.abort_handle() };
        until(|| current_status().is_some()).await;
        IN_CALLBACK.with(|busy| busy.set(true));
        let callback = CallbackGuard;
        unsafe {
            SendMessageW(hwnd, WM_CLOSE, 0, 0);
            assert_ne!(IsWindow(hwnd), 0);
        }
        drop(callback);
        assert!(!IN_CALLBACK.with(Cell::get));
        until(|| WINDOW.with(Cell::get).is_null() && worker.is_finished()).await;
        unsafe {
            assert_eq!(IsWindow(hwnd), 0);
            assert_eq!(IsWindow(key), 0);
        }
        // Also exercise guard-driven teardown while a window is still alive.
        let reopened = unsafe { open(client.clone(), SESSION) };
        let reopened_worker =
            unsafe { (&*(GetWindowLongPtrW(reopened, GWLP_USERDATA) as *const State)).worker.abort_handle() };
        drop(guard);
        until(|| reopened_worker.is_finished()).await;
        assert!(WINDOW.with(Cell::get).is_null());
        assert!(current_status().is_none());
        unsafe {
            assert_eq!(IsWindow(reopened), 0);
        }
    }
    drop(client);
    timeout(DEADLINE, &mut server.task).await.expect("mock socket must close").unwrap();
}
