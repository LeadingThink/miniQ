//! Main window lifecycle, control creation, theme brushes & state synchronization.

use super::super::{chat_view, dialog_style, layout, paint, settings, theme, widgets};
use super::{model_status::SettingsSnapshot, procedure, Requests, Window};
use crate::rpc::RpcClient;
use crate::{chat::ChatViewModel, controller, tray};
use layout::*;
use paint::{FontSet, GdiPlusSession};
use std::ptr::{null, null_mut};
use theme::{Palette, ThemeMode};
use tokio::runtime::Handle;
use widgets::install_hover;
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, RECT, WPARAM},
    Graphics::Gdi::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Controls::{EM_SETLIMITTEXT, EM_SETMARGINS},
        Input::KeyboardAndMouse::{EnableWindow, IsWindowEnabled},
        WindowsAndMessaging::*,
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

    pub(super) fn toggle_theme(&mut self, hwnd: HWND) {
        self.appearance.mode = self.appearance.mode.toggle();
        dialog_style::set_mode(self.appearance.mode);
        unsafe {
            self.appearance.refresh_colors();
            SetWindowTextW(
                self.control(THEME_TOGGLE),
                wide(self.appearance.mode.toggle_label()).as_ptr(),
            );
            chat_view::set_theme(
                self.control(MESSAGES),
                self.appearance.palette,
                self.appearance.high_contrast,
            );
            RedrawWindow(
                hwnd,
                null(),
                null_mut(),
                RDW_INVALIDATE | RDW_ALLCHILDREN | RDW_ERASE,
            );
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

    pub(super) fn draft_attachment_count(&self) -> u32 {
        self.model
            .active_session
            .as_deref()
            .map(|id| self.attachments.drafts.items(id).len() as u32)
            .unwrap_or(0)
    }

    pub(super) fn pending_interaction_count(&self) -> u32 {
        self.interactions.pending.len() as u32
    }

    pub(super) fn sync_controls(&mut self) {
        let connected = !self.requests.disconnected;
        let drafts = self.draft_attachment_count();
        let pending_interactions = self.pending_interaction_count();
        unsafe {
            enable_if_changed(
                self.control(SEND),
                layout::can_send(
                    self.sending
                        || self.requests.approval_update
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
                self.control(STOP),
                layout::can_stop(
                    self.sending,
                    &self.interactions.status,
                    self.requests.cancel.is_some(),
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
            enable_if_changed(self.control(APPROVAL_MODE), self.can_change_approval());
            let approval = if self.requests.approval_mode.as_deref() == Some("restrictedAuto") {
                "完全授权（受限）"
            } else {
                "审批模式"
            };
            if read_control(self.control(APPROVAL_MODE)) != approval {
                SetWindowTextW(self.control(APPROVAL_MODE), wide(approval).as_ptr());
            }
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

            let hint = if drafts > 0 {
                format!("已附加 {drafts} 个文件 · 点击顶部“附件”管理 · Ctrl+Enter 发送")
            } else {
                "Enter 换行 · Ctrl+Enter 发送 · 支持粘贴图片/文件".into()
            };
            if read_control(self.control(INPUT_HINT)) != hint {
                SetWindowTextW(self.control(INPUT_HINT), wide(&hint).as_ptr());
            }

            if self.appearance.last_preview_badge != drafts {
                self.appearance.last_preview_badge = drafts;
                InvalidateRect(self.control(PREVIEW), null(), 0);
            }
            if self.appearance.last_interaction_badge != pending_interactions {
                self.appearance.last_interaction_badge = pending_interactions;
                InvalidateRect(self.control(INTERACTIONS), null(), 0);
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
        skill_window: None,
        search_window: None,
        attachments: Default::default(),
        sessions: Default::default(),
        dialogs: Default::default(),
    });
    unsafe {
        let instance = GetModuleHandleW(null());
        let class = wide("miniQLegacyWindow");
        let window_class = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: null_mut(),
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
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            layout::scale(1180, state.appearance.dpi),
            layout::scale(780, state.appearance.dpi),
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
            if !state.route_auxiliary(&message)
                && !route_chat_wheel(&message, state.control(MESSAGES))
                && IsDialogMessageW(hwnd, &message) == 0
            {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
    Ok(())
}

pub(super) unsafe fn route_chat_wheel(message: &MSG, chat: HWND) -> bool {
    if message.message != WM_MOUSEWHEEL || message.hwnd == chat || chat.is_null() {
        return false;
    }
    let point_x = (message.lParam & 0xFFFF) as i16 as i32;
    let point_y = ((message.lParam >> 16) & 0xFFFF) as i16 as i32;
    let mut rect: RECT = std::mem::zeroed();
    if GetWindowRect(chat, &mut rect) == 0
        || point_x < rect.left
        || point_x >= rect.right
        || point_y < rect.top
        || point_y >= rect.bottom
    {
        return false;
    }
    SendMessageW(chat, WM_MOUSEWHEEL, message.wParam, message.lParam);
    true
}

pub(super) unsafe fn create_controls(hwnd: HWND, state: &mut Window) -> bool {
    let base = WS_CHILD | WS_VISIBLE | WS_TABSTOP;
    let owner_btn = base | BS_OWNERDRAW as u32;
    let multiline = base | WS_VSCROLL | ES_MULTILINE as u32 | ES_AUTOVSCROLL as u32;
    let directory_style = base | ES_READONLY as u32 | ES_AUTOHSCROLL as u32;
    // WinUser.h: vertically center single-line text in a STATIC control.
    const SS_CENTERIMAGE: u32 = 0x0200;
    let static_label = WS_CHILD | WS_VISIBLE | SS_CENTERIMAGE;

    for (id, class, title, style) in [
        (BRAND, "STATIC", "miniQ", static_label),
        (SUBTITLE, "STATIC", "Legacy", static_label),
        (
            THEME_TOGGLE,
            "BUTTON",
            state.appearance.mode.toggle_label(),
            owner_btn,
        ),
        (NEW, "BUTTON", "新建会话", owner_btn),
        (SEARCH, "BUTTON", "搜索会话", owner_btn),
        (SKILLS, "BUTTON", "技能库", owner_btn),
        (SESSION_TITLE, "STATIC", "我的会话", static_label),
        (REFRESH, "BUTTON", "刷新", owner_btn),
        (RENAME, "BUTTON", "重命名", owner_btn),
        (DELETE, "BUTTON", "删除", owner_btn),
        (
            SESSIONS,
            "LISTBOX",
            "",
            base | WS_VSCROLL
                | LBS_OWNERDRAWFIXED as u32
                | LBS_HASSTRINGS as u32
                | LBS_NOINTEGRALHEIGHT as u32
                | LBS_NOTIFY as u32,
        ),
        (
            EMPTY_SESSIONS,
            "STATIC",
            "还没有会话\r\n\r\n点击上方“新建会话”\r\n选择项目目录后开始",
            WS_CHILD | WS_VISIBLE,
        ),
        (MODEL_STATUS, "STATIC", "正在读取模型设置…", static_label),
        (OLDER, "BUTTON", "更早消息", owner_btn),
        (PREVIEW, "BUTTON", "附件", owner_btn),
        (INTERACTIONS, "BUTTON", "审批", owner_btn),
        (SETTINGS, "BUTTON", "模型设置", owner_btn),
        (DIRECTORY_LABEL, "STATIC", "工作目录", static_label),
        (DIRECTORY, "EDIT", "", directory_style),
        (APPROVAL_MODE, "BUTTON", "审批模式", owner_btn),
        (EDITOR, "EDIT", "", multiline | ES_WANTRETURN as u32),
        (
            INPUT_HINT,
            "STATIC",
            "Enter 换行 · Ctrl+Enter 发送 · 支持粘贴图片/文件",
            static_label,
        ),
        (STOP, "BUTTON", "终止", owner_btn),
        (SEND, "BUTTON", "发送", owner_btn),
        (STATUS, "STATIC", "连接中…", static_label),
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
        state.appearance.apply_control_font(control, id);
        // WM_MEASUREITEM is synchronous during WM_CREATE and the parent's
        // dispatch guard cannot reborrow Window. Set the authoritative row
        // height after creation/font assignment, before populating the list.
        if id == SESSIONS
            && SendMessageW(
                control,
                LB_SETITEMHEIGHT,
                0,
                layout::scale(SESSION_ROW_HEIGHT, state.appearance.dpi) as isize,
            ) == LB_ERR as isize
        {
            return false;
        }
        if class == "BUTTON" {
            install_hover(control);
        }
        if class == "EDIT" {
            if !crate::ui::text_edit::install(control) {
                return false;
            }
            SendMessageW(control, EM_SETLIMITTEXT, 0x7fff_fffe, 0);
            SendMessageW(
                control,
                EM_SETMARGINS,
                (EC_LEFTMARGIN | EC_RIGHTMARGIN) as usize,
                layout::scale(4, state.appearance.dpi) as isize * 0x10001,
            );
        }
        state.controls.push((id, control));
        if id == EDITOR && !super::attachment_host::subclass(control, &state.attachments) {
            return false;
        }
    }

    let chat_hwnd = chat_view::create(
        hwnd,
        MESSAGES,
        state.appearance.palette,
        state.appearance.dpi,
        state.appearance.high_contrast,
    );
    if chat_hwnd.is_null() {
        return false;
    }
    state.controls.push((MESSAGES, chat_hwnd));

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
        InvalidateRect(hwnd, null(), 0);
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
    _gdiplus: Option<GdiPlusSession>,
    pub dpi: i32,
    pub mode: ThemeMode,
    pub palette: Palette,
    pub fonts: FontSet,
    canvas_brush: HBRUSH,
    sidebar_brush: HBRUSH,
    header_brush: HBRUSH,
    surface_brush: HBRUSH,
    subtle_brush: HBRUSH,
    pub high_contrast: bool,
    pub editor_focused: bool,
    pub last_preview_badge: u32,
    pub last_interaction_badge: u32,
}

impl Appearance {
    pub unsafe fn minimum(&self, lparam: LPARAM) {
        let info = &mut *(lparam as *mut MINMAXINFO);
        let mut rect = RECT {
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
        let gdiplus = GdiPlusSession::start();
        let dc = GetDC(null_mut());
        let dpi = if dc.is_null() {
            96
        } else {
            GetDeviceCaps(dc, LOGPIXELSY as i32).max(96)
        };
        if !dc.is_null() {
            ReleaseDC(null_mut(), dc);
        }
        let mode = dialog_style::current_mode();
        let mut result = Self {
            _gdiplus: gdiplus,
            dpi,
            mode,
            palette: Palette::for_mode(mode),
            fonts: FontSet::new(dpi),
            canvas_brush: null_mut(),
            sidebar_brush: null_mut(),
            header_brush: null_mut(),
            surface_brush: null_mut(),
            subtle_brush: null_mut(),
            high_contrast: false,
            editor_focused: false,
            last_preview_badge: u32::MAX,
            last_interaction_badge: u32::MAX,
        };
        result.refresh_colors();
        result
    }

    pub unsafe fn set_editor_focused(&mut self, hwnd: HWND, focused: bool) {
        if self.editor_focused != focused {
            self.editor_focused = focused;
            let mut client = std::mem::zeroed();
            GetClientRect(hwnd, &mut client);
            let card = layout::chrome(client.right, client.bottom, self.dpi).composer_card;
            let rect = RECT {
                left: card.x - 2,
                top: card.y - 2,
                right: card.x + card.width + 2,
                bottom: card.y + card.height + 2,
            };
            InvalidateRect(hwnd, &rect, 0);
        }
    }

    pub unsafe fn refresh_colors(&mut self) {
        let mut contrast = HighContrast {
            size: std::mem::size_of::<HighContrast>() as u32,
            flags: 0,
            scheme: null_mut(),
        };
        self.high_contrast = SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.size,
            (&mut contrast as *mut HighContrast).cast(),
            0,
        ) != 0
            && contrast.flags & 1 != 0;
        self.palette = Palette::for_mode(self.mode);
        for brush in [
            self.canvas_brush,
            self.sidebar_brush,
            self.header_brush,
            self.surface_brush,
            self.subtle_brush,
        ] {
            if !brush.is_null() {
                DeleteObject(brush as _);
            }
        }
        if self.high_contrast {
            let face = GetSysColor(COLOR_BTNFACE);
            let win = GetSysColor(COLOR_WINDOW);
            self.canvas_brush = CreateSolidBrush(face);
            self.sidebar_brush = CreateSolidBrush(face);
            self.header_brush = CreateSolidBrush(face);
            self.surface_brush = CreateSolidBrush(win);
            self.subtle_brush = CreateSolidBrush(win);
        } else {
            self.canvas_brush = CreateSolidBrush(self.palette.canvas.colorref());
            self.sidebar_brush = CreateSolidBrush(self.palette.sidebar.colorref());
            self.header_brush = CreateSolidBrush(self.palette.header.colorref());
            self.surface_brush = CreateSolidBrush(self.palette.surface.colorref());
            self.subtle_brush = CreateSolidBrush(self.palette.surface_subtle.colorref());
        }
    }

    pub unsafe fn apply_control_font(&self, hwnd: HWND, id: usize) {
        let font = match id {
            BRAND => self.fonts.brand,
            SESSION_TITLE | MODEL_STATUS => self.fonts.small_bold,
            SUBTITLE | DIRECTORY_LABEL | INPUT_HINT | STATUS | EMPTY_SESSIONS => self.fonts.small,
            _ => self.fonts.body,
        };
        SendMessageW(hwnd, WM_SETFONT, font as usize, 1);
    }

    pub unsafe fn color(&self, message: u32, wparam: WPARAM, lparam: LPARAM) -> isize {
        let dc = wparam as HDC;
        let id = GetDlgCtrlID(lparam as HWND) as usize;
        let (bg, brush, fg) = if self.high_contrast {
            let is_edit = message == WM_CTLCOLOREDIT || message == WM_CTLCOLORLISTBOX;
            (
                GetSysColor(if is_edit { COLOR_WINDOW } else { COLOR_BTNFACE }),
                if is_edit {
                    self.surface_brush
                } else {
                    self.canvas_brush
                },
                GetSysColor(if is_edit {
                    COLOR_WINDOWTEXT
                } else {
                    COLOR_BTNTEXT
                }),
            )
        } else {
            match id {
                BRAND => (
                    self.palette.sidebar.colorref(),
                    self.sidebar_brush,
                    self.palette.text.colorref(),
                ),
                SUBTITLE | SESSION_TITLE | EMPTY_SESSIONS => (
                    self.palette.sidebar.colorref(),
                    self.sidebar_brush,
                    self.palette.text_dim.colorref(),
                ),
                SESSIONS => (
                    self.palette.sidebar.colorref(),
                    self.sidebar_brush,
                    self.palette.text.colorref(),
                ),
                MODEL_STATUS => (
                    self.palette.header.colorref(),
                    self.header_brush,
                    self.palette.text_mid.colorref(),
                ),
                DIRECTORY_LABEL => (
                    self.palette.surface_subtle.colorref(),
                    self.subtle_brush,
                    self.palette.text_dim.colorref(),
                ),
                DIRECTORY => (
                    self.palette.surface_subtle.colorref(),
                    self.subtle_brush,
                    self.palette.text_mid.colorref(),
                ),
                EDITOR => (
                    self.palette.surface.colorref(),
                    self.surface_brush,
                    self.palette.text.colorref(),
                ),
                INPUT_HINT => (
                    self.palette.surface.colorref(),
                    self.surface_brush,
                    self.palette.text_dim.colorref(),
                ),
                STATUS => (
                    self.palette.canvas.colorref(),
                    self.canvas_brush,
                    self.palette.text_dim.colorref(),
                ),
                _ => (
                    self.palette.canvas.colorref(),
                    self.canvas_brush,
                    self.palette.text.colorref(),
                ),
            }
        };
        SetBkColor(dc, bg);
        SetTextColor(dc, fg);
        brush as isize
    }
}

impl Drop for Appearance {
    fn drop(&mut self) {
        unsafe {
            for brush in [
                self.canvas_brush,
                self.sidebar_brush,
                self.header_brush,
                self.surface_brush,
                self.subtle_brush,
            ] {
                if !brush.is_null() {
                    DeleteObject(brush as _);
                }
            }
        }
    }
}
