//! Modeless cross-session search. Database RPC never blocks the UI thread.
use super::{native::wide, search_layout::*};
use crate::{
    rpc::RpcClient,
    search::{Page, Request, Search},
};
use std::{
    cell::Cell,
    ptr::{null, null_mut},
    sync::mpsc,
};
use tokio::{runtime::Handle, task::JoinHandle};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    Graphics::Gdi::{GetSysColorBrush, COLOR_WINDOW},
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Controls::EM_SETLIMITTEXT,
        Input::KeyboardAndMouse::{EnableWindow, SetFocus},
        WindowsAndMessaging::*,
    },
};

thread_local! { static BUSY: Cell<bool> = const { Cell::new(false) }; }
struct Guard;
impl Guard {
    fn enter() -> Option<Self> {
        BUSY.with(|busy| if busy.replace(true) { None } else { Some(Self) })
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        BUSY.with(|busy| busy.set(false));
    }
}

struct State {
    controls: Vec<(usize, HWND)>,
    style: crate::ui::dialog_style::SubwindowStyle,
    search: Search,
    client: RpcClient,
    runtime: Handle,
    task: Option<JoinHandle<()>>,
    sender: mpsc::Sender<(Request, Result<Page, String>)>,
    replies: mpsc::Receiver<(Request, Result<Page, String>)>,
    actions: mpsc::Sender<String>,
    connected: bool,
    can_navigate: bool,
}
impl State {
    fn control(&self, id: usize) -> HWND {
        self.controls
            .iter()
            .find(|(key, _)| *key == id)
            .map_or(null_mut(), |(_, hwnd)| *hwnd)
    }
    fn text(&self, id: usize, text: &str) {
        let text = text.replace('\0', "\\0");
        if read(self.control(id)) == text {
            return;
        }
        unsafe {
            SetWindowTextW(self.control(id), wide(&text).as_ptr());
        }
    }
    fn selected(&self) -> Option<&crate::search::Hit> {
        let index = unsafe { SendMessageW(self.control(RESULTS), LB_GETCURSEL, 0, 0) };
        self.search.hits.get(index as usize)
    }
    fn sync(&self) {
        unsafe {
            EnableWindow(
                self.control(FIND),
                (self.connected && !read(self.control(QUERY)).trim().is_empty()) as i32,
            );
            EnableWindow(
                self.control(MORE),
                (self.connected && self.search.pending.is_none() && self.search.next.is_some())
                    as i32,
            );
            EnableWindow(
                self.control(OPEN),
                (self.can_navigate && self.selected().is_some()) as i32,
            );
        }
    }
    fn render(&self) {
        unsafe {
            SendMessageW(self.control(RESULTS), LB_RESETCONTENT, 0, 0);
            let mut extent = 0;
            for hit in &self.search.hits {
                let label = hit.label();
                extent = extent.max(label.encode_utf16().count() * 18);
                SendMessageW(
                    self.control(RESULTS),
                    LB_ADDSTRING,
                    0,
                    wide(&label).as_ptr() as isize,
                );
            }
            SendMessageW(self.control(RESULTS), LB_SETHORIZONTALEXTENT, extent, 0);
        }
        self.text(
            DETAIL,
            "选择左侧结果，查看完整匹配正文；双击结果或点击“打开对应会话”。",
        );
        self.status();
    }
    fn status(&self) {
        let text = if !self.connected {
            "后台连接已断开，已有结果保留；请重启后重试".into()
        } else if let Some(error) = &self.search.error {
            format!("搜索失败：{error}；已有结果保留，可重试")
        } else if self.search.pending.is_some() {
            format!("正在搜索「{}」…", self.search.query)
        } else if self.search.query.is_empty() {
            "搜索全部已保存会话的用户与助手正文；每个会话显示最近一条匹配消息。".into()
        } else {
            format!(
                "「{}」已找到 {} 个会话{}",
                self.search.query,
                self.search.hits.len(),
                if self.search.next.is_some() {
                    "，点击“加载更多”继续"
                } else {
                    "，已显示全部结果"
                }
            )
        };
        self.text(STATUS, &text);
        self.sync();
    }
    fn start(&mut self, more: bool) {
        if !self.connected {
            return;
        }
        let Some(request) = self.search.begin(&read(self.control(QUERY)), more) else {
            self.status();
            return;
        };
        if let Some(task) = self.task.take() {
            task.abort();
        }
        if !more {
            self.render();
        }
        let client = self.client.clone();
        let sender = self.sender.clone();
        self.task = Some(self.runtime.spawn(async move {
            let result = request.execute(&client).await;
            let _ = sender.send((request, result));
        }));
        self.status();
    }
    fn poll(&mut self) {
        while let Ok((request, result)) = self.replies.try_recv() {
            let selected = self.selected().map(|hit| hit.session_id.clone());
            if self.search.finish(&request, result) {
                self.task = None;
                self.render();
                if let Some(index) = self
                    .search
                    .hits
                    .iter()
                    .position(|hit| Some(&hit.session_id) == selected.as_ref())
                {
                    unsafe {
                        SendMessageW(self.control(RESULTS), LB_SETCURSEL, index, 0);
                    }
                    self.select();
                }
            }
        }
    }
    fn select(&self) {
        if let Some(hit) = self.selected() {
            self.text(DETAIL, &hit.detail());
        }
        self.sync();
    }
    fn open(&self) {
        if self.can_navigate {
            if let Some(hit) = self.selected() {
                let _ = self.actions.send(hit.session_id.clone());
            }
        }
    }
    fn command(&mut self, wp: WPARAM) {
        let id = wp & 0xffff;
        let code = wp >> 16;
        match (id, code) {
            (QUERY, code) if code == EN_CHANGE as usize => {
                if let Some(task) = self.task.take() {
                    task.abort();
                }
                self.search.clear();
                self.render();
            }
            (RESULTS, code) if code == LBN_SELCHANGE as usize => self.select(),
            (RESULTS, code) if code == LBN_DBLCLK as usize => self.open(),
            (FIND, code) if code == BN_CLICKED as usize => self.start(false),
            (MORE, code) if code == BN_CLICKED as usize => self.start(true),
            (OPEN, code) if code == BN_CLICKED as usize => self.open(),
            _ => {}
        }
    }
}

pub(super) struct SearchWindow {
    hwnd: HWND,
    state: Box<State>,
    pub actions: mpsc::Receiver<String>,
}
impl SearchWindow {
    pub fn new(owner: HWND, client: RpcClient, runtime: Handle) -> Result<Self, String> {
        let (sender, replies) = mpsc::channel();
        let (actions, receive) = mpsc::channel();
        let mut state = Box::new(State {
            controls: vec![],
            style: unsafe { crate::ui::dialog_style::SubwindowStyle::new() },
            search: Search::default(),
            client,
            runtime,
            task: None,
            sender,
            replies,
            actions,
            connected: true,
            can_navigate: true,
        });
        let _guard = Guard::enter().ok_or("搜索窗口正在更新")?;
        let hwnd = unsafe {
            let instance = GetModuleHandleW(null());
            let class = wide("miniQ.Win7.Search");
            let spec = WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: GetSysColorBrush(COLOR_WINDOW),
                lpszClassName: class.as_ptr(),
                ..Default::default()
            };
            RegisterClassW(&spec);
            CreateWindowExW(
                WS_EX_CONTROLPARENT,
                class.as_ptr(),
                wide("miniQ · 搜索全部会话").as_ptr(),
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                1000,
                740,
                owner,
                null_mut(),
                instance,
                (&mut *state as *mut State).cast(),
            )
        };
        if hwnd.is_null() {
            return Err("无法创建会话搜索窗口".into());
        }
        if !unsafe { create_controls(hwnd, &mut state) } {
            unsafe {
                DestroyWindow(hwnd);
            }
            return Err("无法创建会话搜索控件".into());
        }
        state.render();
        Ok(Self {
            hwnd,
            state,
            actions: receive,
        })
    }
    pub fn sync(&mut self, connected: bool, can_navigate: bool) {
        let Some(_guard) = Guard::enter() else {
            return;
        };
        self.state.connected = connected;
        self.state.can_navigate = can_navigate;
        self.state.poll();
        self.state.status();
    }
    pub fn show(&self) {
        unsafe {
            ShowWindow(self.hwnd, SW_SHOW);
            SetForegroundWindow(self.hwnd);
            SetFocus(self.state.control(QUERY));
        }
    }
    pub fn hide(&self) {
        unsafe {
            ShowWindow(self.hwnd, SW_HIDE);
        }
    }
    pub fn route(&self, message: &MSG) -> bool {
        unsafe { IsDialogMessageW(self.hwnd, message) != 0 }
    }
}
impl Drop for SearchWindow {
    fn drop(&mut self) {
        if let Some(task) = self.state.task.take() {
            task.abort();
        }
        unsafe {
            if IsWindow(self.hwnd) != 0 {
                DestroyWindow(self.hwnd);
            }
        }
    }
}
unsafe fn create_controls(hwnd: HWND, state: &mut State) -> bool {
    let base = WS_CHILD | WS_VISIBLE | WS_TABSTOP;
    for (id, class, title, style) in [
        (QUERY, "EDIT", "", base | WS_BORDER | ES_AUTOHSCROLL as u32),
        (FIND, "BUTTON", "搜索", base | BS_DEFPUSHBUTTON as u32),
        (
            RESULTS,
            "LISTBOX",
            "",
            base | WS_BORDER
                | WS_VSCROLL
                | WS_HSCROLL
                | LBS_NOTIFY as u32
                | LBS_NOINTEGRALHEIGHT as u32,
        ),
        (
            DETAIL,
            "EDIT",
            "",
            base | WS_BORDER
                | WS_VSCROLL
                | ES_MULTILINE as u32
                | ES_AUTOVSCROLL as u32
                | ES_READONLY as u32,
        ),
        (
            STATUS,
            "EDIT",
            "",
            base | ES_MULTILINE as u32 | ES_READONLY as u32 | WS_VSCROLL,
        ),
        (MORE, "BUTTON", "加载更多", base),
        (OPEN, "BUTTON", "打开对应会话", base),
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
        if class == "BUTTON" {
            state.style.style_button(control);
        } else {
            state.style.apply_font(control);
        }
        if class == "EDIT" {
            if !super::text_edit::install(control) {
                return false;
            }
            SendMessageW(control, EM_SETLIMITTEXT, 0x7fff_fffe, 0);
        }
        state.controls.push((id, control));
    }
    resize(hwnd, state);
    true
}
unsafe fn resize(hwnd: HWND, state: &State) {
    let mut rect = std::mem::zeroed();
    GetClientRect(hwnd, &mut rect);
    for item in super::search_layout::bounds(rect.right, rect.bottom) {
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
fn read(hwnd: HWND) -> String {
    unsafe {
        let mut buffer = vec![0u16; GetWindowTextLengthW(hwnd).max(0) as usize + 1];
        let count = GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32).max(0) as usize;
        String::from_utf16_lossy(&buffer[..count])
    }
}
unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        SetWindowLongPtrW(
            hwnd,
            GWLP_USERDATA,
            (*(lp as *const CREATESTRUCTW)).lpCreateParams as isize,
        );
    }
    if msg == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
    }
    if msg == WM_CLOSE {
        ShowWindow(hwnd, SW_HIDE);
        return 0;
    }
    if matches!(
        msg,
        WM_ERASEBKGND | WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_DRAWITEM
    ) {
        if let Some(state) = (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State).as_ref() {
            return match msg {
                WM_ERASEBKGND => state.style.erase(wp, hwnd),
                WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
                    state.style.color(msg, wp)
                }
                WM_DRAWITEM => state.style.draw_item(lp, &[FIND, OPEN], &[]),
                _ => DefWindowProcW(hwnd, msg, wp, lp),
            };
        }
    }
    if !matches!(msg, WM_COMMAND | WM_SIZE | WM_GETMINMAXINFO) {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let Some(_guard) = Guard::enter() else {
        return DefWindowProcW(hwnd, msg, wp, lp);
    };
    let Some(state) = (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut State).as_mut() else {
        return DefWindowProcW(hwnd, msg, wp, lp);
    };
    match msg {
        WM_COMMAND => state.command(wp),
        WM_SIZE => resize(hwnd, state),
        WM_GETMINMAXINFO => {
            let info = &mut *(lp as *mut MINMAXINFO);
            info.ptMinTrackSize.x = 820;
            info.ptMinTrackSize.y = 600;
        }
        _ => {}
    }
    0
}

#[cfg(test)]
#[path = "search_native_tests.rs"]
mod tests;
