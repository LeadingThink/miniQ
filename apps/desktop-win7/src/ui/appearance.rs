use super::super::{layout, settings};
use super::{model_status::SettingsSnapshot, procedure, Requests, Window};
use crate::rpc::RpcClient;
use crate::{chat::ChatViewModel, controller, tray};
use layout::*;
use std::ptr::{null, null_mut};
use tokio::runtime::Handle;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::*,
};
use windows_sys::Win32::{
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Controls::{EM_SETLIMITTEXT, EM_SETMARGINS},
        Input::KeyboardAndMouse::{EnableWindow, IsWindowEnabled},
    },
};

// Win7 HIGHCONTRASTW ABI, kept local to avoid requiring an additional
// windows-sys Accessibility feature solely for this system-color query.
#[repr(C)]
struct HighContrast {
    size: u32,
    flags: u32,
    scheme: *mut u16,
}

impl Window {
    pub(super) fn show_settings(&self, hwnd: HWND) {
        if unsafe {
            settings::show(
                hwnd,
                self.client.clone(),
                self.runtime.clone(),
                self.model.active_session.clone(),
            )
        }
        .is_err()
        {
            self.status("无法打开模型设置，请稍后重试");
        }
    }
    pub(super) fn control(&self, id: usize) -> HWND {
        self.controls
            .iter()
            .find(|(key, _)| *key == id)
            .map(|(_, hwnd)| *hwnd)
            .unwrap_or(null_mut())
    }
    pub(super) fn status(&self, text: &str) {
        let text = match self
            .model
            .active_session
            .as_ref()
            .and_then(|id| self.sessions.errors.get(id).map(|error| (id, error)))
        {
            Some((id, error)) => format!("{text}；会话 {id} 操作失败：{error}"),
            None => text.to_owned(),
        };
        unsafe {
            SetWindowTextW(self.control(STATUS), wide(&text).as_ptr());
        }
    }
    pub(super) fn sync_controls(&self) {
        let connected = !self.requests.disconnected;
        unsafe {
            enable_if_changed(
                self.control(SEND),
                layout::can_send(
                    self.sending
                        || self.sessions.pending.is_some()
                        || self
                            .model
                            .active_session
                            .as_deref()
                            .is_some_and(|session| self.attachments.pending.busy(session)),
                    self.loading,
                    self.settings_snapshot.ready(),
                    !connected,
                    self.model.active_session.is_some(),
                ),
            );
            enable_if_changed(
                self.control(OLDER),
                connected
                    && !self.loading
                    && self.requests.older.is_none()
                    && self.cursor.is_some(),
            );
            for id in [NEW, SESSIONS] {
                enable_if_changed(self.control(id), self.requests.can_navigate());
            }
            enable_if_changed(self.control(REFRESH), connected);
            enable_if_changed(self.control(RENAME), self.can_manage(false));
            enable_if_changed(self.control(DELETE), self.can_manage(true));
            let empty = self.control(EMPTY_SESSIONS);
            if (IsWindowVisible(empty) != 0) != self.model.sessions.is_empty() {
                ShowWindow(
                    empty,
                    if self.model.sessions.is_empty() {
                        SW_SHOW
                    } else {
                        SW_HIDE
                    },
                );
            }
            let label = if connected {
                self.settings_snapshot.label()
            } else {
                "后台连接已断开 · 请重启应用".into()
            };
            if read_control(self.control(MODEL_STATUS)) != label {
                SetWindowTextW(self.control(MODEL_STATUS), wide(&label).as_ptr());
            }
        }
    }
}

pub fn run_native_chat_window(
    title: &str,
    client: RpcClient,
    model: ChatViewModel,
    runtime: Handle,
) -> Result<(), String> {
    let mut state = Box::new(Window {
        bridge: controller::start(client.clone(), &runtime),
        settings_snapshot: SettingsSnapshot::start(client.clone(), &runtime),
        client,
        runtime,
        appearance: unsafe { Appearance::new() },
        model,
        controls: Vec::new(),
        streaming: String::new(),
        cursor: None,
        sending: false,
        pending_events: Vec::new(),
        loading: false,
        last_sequence: 0,
        requests: Requests::default(),
        interactions: crate::interaction::SessionInteraction::default(),
        interaction_window: None,
        attachments: Default::default(),
        sessions: Default::default(),
        dialogs: Default::default(),
    });
    unsafe {
        let instance = GetModuleHandleW(null());
        let class = wide("miniQLegacyWindow");
        let window_class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: (COLOR_WINDOW + 1) as _,
            lpszClassName: class.as_ptr(),
            ..std::mem::zeroed()
        };
        if RegisterClassW(&window_class) == 0 {
            return Err("注册原生窗口失败".into());
        }
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            wide(title).as_ptr(),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            layout::scale(1100, state.appearance.dpi),
            layout::scale(760, state.appearance.dpi),
            null_mut(),
            null_mut(),
            instance,
            (&mut *state as *mut Window).cast(),
        );
        if hwnd.is_null() {
            return Err("创建原生窗口失败".into());
        }
        if let Err(error) = tray::install(hwnd) {
            DestroyWindow(hwnd);
            return Err(error);
        }
        if SetTimer(hwnd, 1, 50, None) == 0 {
            DestroyWindow(hwnd);
            return Err("创建 UI 通知定时器失败".into());
        }
        ShowWindow(hwnd, SW_SHOW);
        let mut message: MSG = std::mem::zeroed();
        loop {
            let result = GetMessageW(&mut message, null_mut(), 0, 0);
            if result == -1 {
                DestroyWindow(hwnd);
                return Err("Win32 消息循环失败".into());
            }
            if result == 0 {
                break;
            }
            let interaction_routed = state
                .interaction_window
                .as_ref()
                .is_some_and(|window| window.route(&message));
            if !interaction_routed
                && !state.attachments.route(&message)
                && !settings::route(&message)
                && IsDialogMessageW(hwnd, &message) == 0
            {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
    Ok(())
}

pub(super) unsafe fn create_controls(hwnd: HWND, state: &mut Window) -> bool {
    let base = WS_CHILD | WS_VISIBLE | WS_TABSTOP;
    let multiline = base | WS_BORDER | WS_VSCROLL | ES_MULTILINE as u32 | ES_AUTOVSCROLL as u32;
    let directory_style = base | WS_BORDER | ES_READONLY as u32 | ES_AUTOHSCROLL as u32;
    for (id, class, title, style) in [
        (BRAND, "STATIC", "miniQ", WS_CHILD | WS_VISIBLE),
        (SUBTITLE, "STATIC", "本地智能助手", WS_CHILD | WS_VISIBLE),
        (
            MODEL_STATUS,
            "STATIC",
            "正在读取模型设置…",
            WS_CHILD | WS_VISIBLE,
        ),
        (SETTINGS, "BUTTON", "模型设置", base),
        (SESSION_TITLE, "STATIC", "我的会话", WS_CHILD | WS_VISIBLE),
        (
            EMPTY_SESSIONS,
            "STATIC",
            "还没有会话\r\n\r\n点击“新建会话”\r\n选择项目目录后开始",
            WS_CHILD | WS_VISIBLE,
        ),
        (
            INPUT_HINT,
            "STATIC",
            "输入消息 · Enter 换行，点击发送提交",
            WS_CHILD | WS_VISIBLE,
        ),
        (NEW, "BUTTON", "新建会话", base),
        (REFRESH, "BUTTON", "刷新列表", base),
        (RENAME, "BUTTON", "重命名", base),
        (DELETE, "BUTTON", "删除会话", base),
        (
            SESSIONS,
            "LISTBOX",
            "",
            base | WS_BORDER | WS_VSCROLL | LBS_NOINTEGRALHEIGHT as u32 | LBS_NOTIFY as u32,
        ),
        (MESSAGES, "EDIT", "", multiline | ES_READONLY as u32),
        (DIRECTORY_LABEL, "STATIC", "工作目录", WS_CHILD | WS_VISIBLE),
        (DIRECTORY, "EDIT", "", directory_style),
        (EDITOR, "EDIT", "", multiline | ES_WANTRETURN as u32),
        (SEND, "BUTTON", "发送", base | BS_DEFPUSHBUTTON as u32),
        (OLDER, "BUTTON", "更早消息", base),
        (PREVIEW, "BUTTON", "附件管理", base),
        (INTERACTIONS, "BUTTON", "审批与回答", base),
        (STATUS, "STATIC", "连接中…", WS_CHILD | WS_VISIBLE),
    ] {
        let control = CreateWindowExW(
            0,
            wide(class).as_ptr(),
            wide(title).as_ptr(),
            style,
            0,
            0,
            0,
            0,
            hwnd,
            id as _,
            GetModuleHandleW(null()),
            null(),
        );
        if control.is_null() {
            return false;
        }
        state.appearance.apply_font(control, id == BRAND);
        if class == "EDIT" {
            if !crate::ui::text_edit::install(control) {
                return false;
            }
            SendMessageW(control, EM_SETLIMITTEXT, 0x7fff_fffe, 0);
            SendMessageW(
                control,
                EM_SETMARGINS,
                (EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize,
                layout::scale(12, state.appearance.dpi) as isize * 0x10001,
            );
        }
        state.controls.push((id, control));
        if id == EDITOR && !super::attachment_host::subclass(control, &state.attachments) {
            return false;
        }
    }
    layout(hwnd, state);
    state.render();
    state.sync_controls();
    true
}

pub(super) unsafe fn layout(hwnd: HWND, state: &Window) {
    let mut rect = std::mem::zeroed();
    GetClientRect(hwnd, &mut rect);
    for item in layout::bounds(rect.right, rect.bottom, state.appearance.dpi) {
        MoveWindow(
            state.control(item.id),
            item.x,
            item.y,
            item.width,
            item.height,
            1,
        );
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

unsafe fn enable_if_changed(hwnd: HWND, enabled: bool) {
    if (IsWindowEnabled(hwnd) != 0) != enabled {
        EnableWindow(hwnd, enabled as i32);
    }
}

pub(super) fn read_control(hwnd: HWND) -> String {
    unsafe {
        let length = GetWindowTextLengthW(hwnd).max(0) as usize;
        let mut buffer = vec![0u16; length + 1];
        let copied = GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32).max(0) as usize;
        String::from_utf16_lossy(&buffer[..copied])
    }
}

pub struct Appearance {
    pub dpi: i32,
    body: HFONT,
    title: HFONT,
    background: HBRUSH,
    surface: HBRUSH,
    high_contrast: bool,
}

impl Appearance {
    pub unsafe fn minimum(&self, lparam: LPARAM) {
        let info = &mut *(lparam as *mut MINMAXINFO);
        let mut rect = windows_sys::Win32::Foundation::RECT {
            left: 0,
            top: 0,
            right: layout::scale(MIN_WIDTH, self.dpi),
            bottom: layout::scale(MIN_HEIGHT, self.dpi),
        };
        AdjustWindowRectEx(&mut rect, WS_OVERLAPPEDWINDOW, 0, 0);
        info.ptMinTrackSize.x = rect.right - rect.left;
        info.ptMinTrackSize.y = rect.bottom - rect.top;
    }

    pub unsafe fn new() -> Self {
        let dc = GetDC(null_mut());
        let dpi = if dc.is_null() {
            96
        } else {
            GetDeviceCaps(dc, LOGPIXELSY as i32).max(96)
        };
        if !dc.is_null() {
            ReleaseDC(null_mut(), dc);
        }
        let font = |size, weight| {
            CreateFontW(
                -layout::scale(size, dpi),
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                CLEARTYPE_QUALITY as u32,
                0,
                wide("Segoe UI").as_ptr(),
            )
        };
        let mut result = Self {
            dpi,
            body: font(16, 400),
            title: font(28, 600),
            background: null_mut(),
            surface: null_mut(),
            high_contrast: false,
        };
        result.refresh_colors();
        result
    }

    pub unsafe fn refresh_colors(&mut self) {
        let mut contrast = HighContrast {
            size: std::mem::size_of::<HighContrast>() as u32,
            flags: 0,
            scheme: null_mut(),
        };
        // SPI_GETHIGHCONTRAST and GetDeviceCaps are supported on Windows 7.
        self.high_contrast = SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.size,
            (&mut contrast as *mut HighContrast).cast(),
            0,
        ) != 0
            && contrast.flags & 1 != 0;
        for brush in [self.background, self.surface] {
            if !brush.is_null() {
                DeleteObject(brush);
            }
        }
        self.background = CreateSolidBrush(self.background_color());
        self.surface = CreateSolidBrush(self.surface_color());
    }

    unsafe fn background_color(&self) -> u32 {
        if self.high_contrast {
            GetSysColor(COLOR_BTNFACE)
        } else {
            0x00fb_f8f6
        }
    }

    unsafe fn surface_color(&self) -> u32 {
        if self.high_contrast {
            GetSysColor(COLOR_WINDOW)
        } else {
            0x00ff_ffff
        }
    }

    pub unsafe fn apply_font(&self, hwnd: HWND, heading: bool) {
        let font = if heading { self.title } else { self.body };
        let font = if font.is_null() {
            GetStockObject(DEFAULT_GUI_FONT)
        } else {
            font
        };
        SendMessageW(hwnd, WM_SETFONT, font as usize, 1);
    }

    pub unsafe fn color(&self, message: u32, wparam: WPARAM, lparam: LPARAM) -> isize {
        let dc = wparam as HDC;
        let surface = message == WM_CTLCOLOREDIT
            || message == WM_CTLCOLORLISTBOX
            || GetDlgCtrlID(lparam as HWND) == layout::MESSAGES as i32;
        let color = if surface {
            self.surface_color()
        } else {
            self.background_color()
        };
        SetBkColor(dc, color);
        let text = if surface {
            COLOR_WINDOWTEXT
        } else {
            COLOR_BTNTEXT
        };
        SetTextColor(
            dc,
            if self.high_contrast {
                GetSysColor(text)
            } else {
                0x0038_3029
            },
        );
        if surface {
            self.surface as isize
        } else {
            self.background as isize
        }
    }

    pub unsafe fn erase(&self, wparam: WPARAM, hwnd: HWND) -> isize {
        let mut rect = std::mem::zeroed();
        GetClientRect(hwnd, &mut rect);
        FillRect(wparam as HDC, &rect, self.background);
        1
    }
}

impl Drop for Appearance {
    fn drop(&mut self) {
        unsafe {
            for object in [self.body, self.title, self.background, self.surface] {
                if !object.is_null() {
                    DeleteObject(object);
                }
            }
        }
    }
}
