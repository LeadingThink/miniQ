use crate::{
    model_settings::{self, ApiProtocol, ModelSettings, SavedSettings},
    rpc::RpcClient,
};
use sha2::{Digest, Sha256};
use std::{
    cell::{Cell, RefCell},
    ptr::{null, null_mut},
    rc::Rc,
    sync::mpsc,
};
use tokio::{runtime::Handle, sync::mpsc as async_mpsc, task::JoinHandle};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    Graphics::Gdi::{UpdateWindow, COLOR_WINDOW},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Controls::{BST_CHECKED, BST_UNCHECKED},
        Input::KeyboardAndMouse::EnableWindow,
        Shell::ShellExecuteW,
        WindowsAndMessaging::*,
    },
};

#[path = "settings_controls.rs"]
mod settings_controls;
use settings_controls::{create_controls, refresh_enabled};

const BASE: usize = 2001;
const MODEL: usize = 2002;
const KEY: usize = 2003;
const PROTOCOL: usize = 2004;
const LOAD_MODELS: usize = 2005;
const SAVE: usize = 2006;
const CLEAR: usize = 2007;
const STATUS: usize = 2008;
const RETRY: usize = 2009;
const KEY_STATUS: usize = 2010;
const QUOTA_FIELDS: usize = 2011;
const OPEN_USAGE: usize = 2012;
const USAGE_STATUS: usize = 2013;
const TIMER: usize = 17;
const USAGE_URL: &str = "https://platform.zaiwenai.com/user";
const QUOTA_UNAVAILABLE: &str = "已用额度：不可读取　套餐额度：不可读取　剩余额度：不可读取";
const USAGE_HINT: &str = "在问用户可登录工作台查看「调用记录」。";

thread_local! {
    static WINDOW: Cell<HWND> = const { Cell::new(null_mut()) };
    static IN_CALLBACK: Cell<bool> = const { Cell::new(false) };
    static SAVED_SETTINGS: RefCell<Option<ModelSettings>> = const { RefCell::new(None) };
}

enum Command {
    Get,
    Models {
        base_url: String,
        api_key: String,
        generation: u64,
    },
    Save {
        params: serde_json::Value,
        session_id: Option<String>,
    },
}
enum Notice {
    Loaded {
        result: Result<ModelSettings, String>,
    },
    Models {
        generation: u64,
        result: Result<Vec<String>, String>,
    },
    Saved {
        result: Result<SavedSettings, String>,
    },
}
struct State {
    controls: Vec<(usize, HWND)>,
    notices: mpsc::Receiver<Notice>,
    commands: async_mpsc::UnboundedSender<Command>,
    worker: JoinHandle<()>,
    style: crate::ui::dialog_style::SubwindowStyle,
    attached: Rc<Cell<bool>>,
    settings: ModelSettings,
    loaded: bool,
    loading: bool,
    saving: bool,
    close_requested: bool,
    session_id: Option<String>,
    generation: u64,
    catalog: Option<(u64, [u8; 32])>,
}
impl Drop for State {
    fn drop(&mut self) {
        self.worker.abort();
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}
fn read(hwnd: HWND) -> String {
    unsafe {
        let length = GetWindowTextLengthW(hwnd).max(0) as usize;
        let mut value = vec![0u16; length + 1];
        let copied = GetWindowTextW(hwnd, value.as_mut_ptr(), value.len() as i32).max(0) as usize;
        String::from_utf16_lossy(&value[..copied])
    }
}
fn control(state: &State, id: usize) -> HWND {
    state
        .controls
        .iter()
        .find(|(key, _)| *key == id)
        .map(|(_, hwnd)| *hwnd)
        .unwrap_or(null_mut())
}
fn set_text(hwnd: HWND, text: &str) {
    unsafe {
        SetWindowTextW(hwnd, wide(text).as_ptr());
    }
}
fn set_status(state: &State, text: &str) {
    set_text(control(state, STATUS), text);
}

unsafe fn open_usage_command(
    hwnd: HWND,
    wparam: WPARAM,
    lparam: LPARAM,
    open: impl FnOnce(&str) -> bool,
) -> bool {
    let button = GetDlgItem(hwnd, OPEN_USAGE as i32);
    if wparam != OPEN_USAGE || button.is_null() || lparam != button as LPARAM {
        return false;
    }
    let status = if open(USAGE_URL) {
        USAGE_HINT.to_owned()
    } else {
        format!("无法打开浏览器，请访问 {USAGE_URL}")
    };
    let label = GetDlgItem(hwnd, USAGE_STATUS as i32);
    if !label.is_null() {
        set_text(label, &status);
    }
    true
}

/// UI-thread snapshot of settings actually read from the daemon, never the draft.
pub fn current_status() -> Option<ModelSettings> {
    SAVED_SETTINGS.with(|value| value.borrow().clone())
}

async fn get_settings(client: &RpcClient) -> Result<ModelSettings, String> {
    client
        .call::<serde_json::Value>("settings.get", serde_json::json!({}))
        .await
        .and_then(ModelSettings::from_get)
}

pub(crate) unsafe fn show(
    owner: HWND,
    client: RpcClient,
    runtime: Handle,
    session_id: Option<String>,
) -> Result<(), String> {
    let existing = WINDOW.with(Cell::get);
    if !existing.is_null() {
        SetForegroundWindow(existing);
        return Ok(());
    }
    let (commands, mut receive) = async_mpsc::unbounded_channel();
    let (output, notices) = mpsc::channel();
    let worker = runtime.spawn(async move {
        while let Some(command) = receive.recv().await {
            let notice = match command {
                Command::Get => Notice::Loaded { result: get_settings(&client).await },
                Command::Models { base_url, api_key, generation } => {
                    let result = client
                        .call::<serde_json::Value>(
                            "settings.models",
                            serde_json::json!({
                                "baseUrl": base_url, "apiKey": (!api_key.trim().is_empty()).then_some(api_key)
                            }),
                        )
                        .await
                        .and_then(model_settings::models_from_response);
                    Notice::Models { generation, result }
                }
                Command::Save { params, session_id } => {
                    let result = match client
                        .call::<serde_json::Value>("settings.update", params)
                        .await
                        .and_then(SavedSettings::from_response)
                    {
                        Ok(saved) => {
                            if let Some(session_id) = session_id {
                                let result = client
                                    .call::<serde_json::Value>(
                                        "session.modelUpdate",
                                        saved.settings.session_update_params(&session_id),
                                    )
                                    .await
                                    .map(|_| ());
                                Ok(saved.finish_session_update(result))
                            } else {
                                Ok(saved)
                            }
                        }
                        Err(error) => Err(error),
                    };
                    Notice::Saved { result }
                }
            };
            if output.send(notice).is_err() {
                break;
            }
        }
    });
    let instance = GetModuleHandleW(null());
    let class = wide("miniQ.Win7.ModelSettings");
    let wnd = WNDCLASSW {
        lpfnWndProc: Some(procedure),
        hInstance: instance,
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        hbrBackground: (COLOR_WINDOW + 1) as _,
        lpszClassName: class.as_ptr(),
        ..std::mem::zeroed()
    };
    RegisterClassW(&wnd);
    let attached = Rc::new(Cell::new(false));
    let pointer = Box::into_raw(Box::new(State {
        controls: Vec::new(),
        notices,
        commands,
        worker,
        style: crate::ui::dialog_style::SubwindowStyle::new(),
        attached: attached.clone(),
        settings: ModelSettings::default(),
        loaded: false,
        loading: false,
        saving: false,
        close_requested: false,
        session_id,
        generation: 0,
        catalog: None,
    }));
    let hwnd = CreateWindowExW(
        WS_EX_DLGMODALFRAME,
        class.as_ptr(),
        wide("miniQ 模型设置").as_ptr(),
        WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
        CW_USEDEFAULT,
        CW_USEDEFAULT,
        620,
        624,
        owner,
        null_mut(),
        instance,
        pointer.cast(),
    );
    if hwnd.is_null() {
        // Once WM_NCCREATE attaches state, WM_NCDESTROY is its sole owner/free path.
        if !attached.get() {
            drop(Box::from_raw(pointer));
        }
        return Err("创建模型设置窗口失败".into());
    }
    WINDOW.with(|slot| slot.set(hwnd));
    if SetTimer(hwnd, TIMER, 50, None) == 0 {
        DestroyWindow(hwnd);
        return Err("创建设置通知定时器失败".into());
    }
    ShowWindow(hwnd, SW_SHOW);
    UpdateWindow(hwnd);
    // Queue through WndProc so the same state guard covers automatic and manual loads.
    PostMessageW(hwnd, WM_COMMAND, RETRY, 0);
    Ok(())
}

pub(crate) unsafe fn route(message: &MSG) -> bool {
    let hwnd = WINDOW.with(Cell::get);
    !hwnd.is_null() && IsDialogMessageW(hwnd, message) != 0
}

unsafe fn clear_checked(state: &State) -> bool {
    SendMessageW(control(state, CLEAR), BM_GETCHECK, 0, 0) == BST_CHECKED as isize
}
unsafe fn apply_settings(state: &State) {
    set_text(control(state, BASE), &state.settings.base_url);
    set_text(control(state, MODEL), &state.settings.model);
    let index = ApiProtocol::ALL
        .iter()
        .position(|value| *value == state.settings.api_protocol)
        .unwrap_or(0);
    SendMessageW(control(state, PROTOCOL), CB_SETCURSEL, index, 0);
}
unsafe fn collect_settings(state: &State) -> (ModelSettings, String) {
    let index = SendMessageW(control(state, PROTOCOL), CB_GETCURSEL, 0, 0) as usize;
    (
        ModelSettings {
            base_url: read(control(state, BASE)),
            model: read(control(state, MODEL)),
            api_protocol: ApiProtocol::ALL.get(index).copied().unwrap_or_default(),
            has_api_key: state.settings.has_api_key,
        },
        read(control(state, KEY)),
    )
}
unsafe fn fingerprint(state: &State) -> [u8; 32] {
    let (settings, key) = collect_settings(state);
    let mut digest = Sha256::new();
    for value in [
        settings.base_url,
        settings.model,
        settings.api_protocol.label().into(),
        key,
    ] {
        digest.update((value.len() as u64).to_le_bytes());
        digest.update(value.as_bytes());
    }
    digest.update([clear_checked(state) as u8]);
    digest.finalize().into()
}
unsafe fn send(state: &State, command: Command) -> bool {
    if state.commands.send(command).is_ok() {
        true
    } else {
        set_status(state, "设置任务已停止，请关闭窗口后重试");
        false
    }
}

unsafe fn command(state: &mut State, id: usize, notification: u32) {
    if matches!(
        (id, notification),
        (BASE | KEY, EN_CHANGE)
            | (MODEL, CBN_EDITCHANGE | CBN_SELCHANGE)
            | (PROTOCOL, CBN_SELCHANGE)
            | (CLEAR, BN_CLICKED)
    ) {
        state.generation = state.generation.wrapping_add(1);
    }
    if notification != BN_CLICKED {
        return;
    }
    if id == RETRY && !state.loading && !state.saving && state.catalog.is_none() {
        if send(state, Command::Get) {
            state.loading = true;
            set_status(state, "正在读取设置…");
        }
    } else if state.loaded && !state.loading && !state.saving {
        match id {
            LOAD_MODELS if state.catalog.is_none() => {
                let (settings, key) = collect_settings(state);
                if clear_checked(state) {
                    set_status(
                        state,
                        "请先保存清除密钥的设置，再查询模型（避免 daemon 复用旧密钥）",
                    );
                } else if !(settings.base_url.trim().starts_with("http://")
                    || settings.base_url.trim().starts_with("https://"))
                {
                    set_status(state, "请填写有效的 http:// 或 https:// API 地址");
                } else {
                    state.generation = state.generation.wrapping_add(1);
                    let generation = state.generation;
                    let draft = fingerprint(state);
                    if send(
                        state,
                        Command::Models {
                            base_url: settings.base_url.trim().into(),
                            api_key: key,
                            generation,
                        },
                    ) {
                        state.catalog = Some((generation, draft));
                        set_status(state, "正在读取模型列表…");
                    }
                }
            }
            SAVE if state.catalog.is_none() => {
                let (settings, key) = collect_settings(state);
                match settings.update_params(&state.settings, &key, clear_checked(state)) {
                    Ok(params) => {
                        if send(
                            state,
                            Command::Save {
                                params,
                                session_id: state.session_id.clone(),
                            },
                        ) {
                            state.saving = true;
                            set_status(state, "正在保存设置并更新当前会话…");
                        }
                    }
                    Err(error) => set_status(state, &error),
                }
            }
            _ => {}
        }
    }
    refresh_enabled(state);
}

unsafe fn publish_settings(state: &mut State, settings: ModelSettings) {
    SAVED_SETTINGS.with(|cache| *cache.borrow_mut() = Some(settings.clone()));
    state.settings = settings;
    state.loaded = true;
    state.generation = state.generation.wrapping_add(1);
    apply_settings(state);
    set_text(control(state, KEY), "");
    SendMessageW(
        control(state, CLEAR),
        BM_SETCHECK,
        BST_UNCHECKED as usize,
        0,
    );
}

unsafe fn poll(hwnd: HWND, state: &mut State) {
    while let Ok(notice) = state.notices.try_recv() {
        match notice {
            Notice::Loaded { result } => {
                state.loading = false;
                match result {
                    Ok(settings) => {
                        publish_settings(state, settings);
                        set_status(state, "设置已读取，可以编辑并保存");
                    }
                    Err(_) => {
                        state.loaded = false;
                        set_status(
                            state,
                            "读取设置失败；请检查 daemon 连接并点击“重新读取设置”",
                        );
                    }
                }
            }
            Notice::Saved { result } => {
                state.saving = false;
                match result {
                    Ok(saved) => {
                        set_status(state, saved.message());
                        publish_settings(state, saved.settings);
                    }
                    Err(_) => set_status(
                        state,
                        "保存失败或响应无效；请检查 daemon 连接并重新读取设置确认",
                    ),
                }
                if state.close_requested {
                    PostMessageW(hwnd, WM_CLOSE, 0, 0);
                }
            }
            Notice::Models { generation, result } => {
                let Some((pending, draft)) = state.catalog else {
                    continue;
                };
                if pending != generation {
                    continue;
                }
                state.catalog = None;
                if generation != state.generation || draft != fingerprint(state) {
                    set_status(state, "输入已变化，已丢弃旧模型查询结果；请重新查询");
                } else {
                    match result {
                        Ok(models) => {
                            let typed = read(control(state, MODEL));
                            SendMessageW(control(state, MODEL), CB_RESETCONTENT, 0, 0);
                            for model in models {
                                SendMessageW(
                                    control(state, MODEL),
                                    CB_ADDSTRING,
                                    0,
                                    wide(&model).as_ptr() as LPARAM,
                                );
                            }
                            set_text(control(state, MODEL), &typed);
                            set_status(state, "模型列表已更新，已保留当前输入");
                        }
                        Err(_) => set_status(state, "模型查询失败；可重新查询或手动输入模型名称"),
                    }
                }
            }
        }
        refresh_enabled(state);
    }
}

struct CallbackGuard;
impl Drop for CallbackGuard {
    fn drop(&mut self) {
        IN_CALLBACK.with(|busy| busy.set(false));
    }
}

unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // Lifecycle messages must never be swallowed by the state-mutation guard.
    match message {
        WM_NCCREATE => {
            let create = &*(lparam as *const CREATESTRUCTW);
            let pointer = create.lpCreateParams as *mut State;
            if pointer.is_null() {
                return 0;
            }
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, pointer as isize);
            (*pointer).attached.set(true);
            return DefWindowProcW(hwnd, message, wparam, lparam);
        }
        WM_CLOSE => {
            if IN_CALLBACK.with(Cell::get) {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            } else {
                let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut State;
                if !pointer.is_null() && (*pointer).saving {
                    (*pointer).close_requested = true;
                    set_status(&*pointer, "正在保存，请等待保存结果后关闭…");
                } else {
                    DestroyWindow(hwnd);
                }
            }
            return 0;
        }
        WM_DESTROY => {
            KillTimer(hwnd, TIMER);
            WINDOW.with(|slot| {
                if slot.get() == hwnd {
                    slot.set(null_mut());
                }
            });
            return 0;
        }
        WM_NCDESTROY => {
            let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut State;
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            let result = DefWindowProcW(hwnd, message, wparam, lparam);
            if !pointer.is_null() {
                drop(Box::from_raw(pointer));
            }
            return result;
        }
        _ => {}
    }
    if !matches!(
        message,
        WM_CREATE
            | WM_TIMER
            | WM_COMMAND
            | WM_ERASEBKGND
            | WM_CTLCOLORSTATIC
            | WM_CTLCOLOREDIT
            | WM_CTLCOLORLISTBOX
            | WM_DRAWITEM
    ) {
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut State;
    if pointer.is_null() {
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    match message {
        WM_ERASEBKGND => return (*pointer).style.erase(wparam, hwnd),
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            return (*pointer).style.color(message, wparam);
        }
        WM_DRAWITEM => return (*pointer).style.draw_item(lparam, &[SAVE], &[]),
        _ => {}
    }
    if IN_CALLBACK.with(|busy| busy.replace(true)) {
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    let _guard = CallbackGuard;
    match message {
        WM_CREATE => {
            if create_controls(hwnd, &mut *pointer) {
                0
            } else {
                -1
            }
        }
        WM_TIMER if wparam == TIMER => {
            poll(hwnd, &mut *pointer);
            0
        }
        WM_COMMAND => {
            if wparam == OPEN_USAGE
                && open_usage_command(hwnd, wparam, lparam, |url| {
                    ShellExecuteW(
                        hwnd,
                        wide("open").as_ptr(),
                        wide(url).as_ptr(),
                        null(),
                        null(),
                        SW_SHOWNORMAL,
                    ) as isize
                        > 32
                })
            {
                return 0;
            }
            command(
                &mut *pointer,
                wparam & 0xffff,
                ((wparam >> 16) & 0xffff) as u32,
            );
            0
        }
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

#[cfg(test)]
#[path = "settings_tests.rs"]
mod tests;
