use crate::interaction::{Key, Pending, SessionInteraction};
use std::{
    cell::Cell,
    collections::HashMap,
    ptr::{null, null_mut},
    sync::mpsc,
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    Graphics::Gdi::COLOR_WINDOW,
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Controls::EM_SETLIMITTEXT, Input::KeyboardAndMouse::EnableWindow, WindowsAndMessaging::*,
    },
};

const REQUESTS: usize = 3101;
const DETAILS: usize = 3102;
const OPTIONS: usize = 3103;
const ANSWER: usize = 3104;
const APPROVE: usize = 3105;
const REJECT: usize = 3106;
const SUBMIT: usize = 3107;
const STATUS: usize = 3108;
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

pub(super) struct Action {
    pub generation: u64,
    pub key: Key,
    pub answer: String,
}
#[derive(Default)]
struct Draft {
    text: String,
    selected: Vec<usize>,
}
struct State {
    controls: Vec<(usize, HWND)>,
    style: crate::ui::dialog_style::SubwindowStyle,
    pending: Vec<Pending>,
    selected: Option<Key>,
    drafts: HashMap<Key, Draft>,
    generation: u64,
    revision: u64,
    connected: bool,
    actions: mpsc::Sender<Action>,
}
pub(super) struct InteractionWindow {
    hwnd: HWND,
    state: Box<State>,
    pub actions: mpsc::Receiver<Action>,
}
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}
fn read(hwnd: HWND) -> String {
    unsafe {
        let mut text = vec![0; GetWindowTextLengthW(hwnd).max(0) as usize + 1];
        let length = GetWindowTextW(hwnd, text.as_mut_ptr(), text.len() as i32).max(0) as usize;
        String::from_utf16_lossy(&text[..length])
    }
}
impl State {
    fn control(&self, id: usize) -> HWND {
        self.controls
            .iter()
            .find(|(key, _)| *key == id)
            .map_or(null_mut(), |(_, hwnd)| *hwnd)
    }
    fn text(&self, id: usize, text: &str) {
        unsafe {
            SetWindowTextW(self.control(id), wide(text).as_ptr());
        }
    }
    fn selected_options(&self) -> Vec<usize> {
        let count =
            unsafe { SendMessageW(self.control(OPTIONS), LB_GETCOUNT, 0, 0) }.max(0) as usize;
        (0..count)
            .filter(|index| unsafe {
                SendMessageW(self.control(OPTIONS), LB_GETSEL, *index, 0) > 0
            })
            .collect()
    }
    fn save_draft(&mut self) {
        if let Some(key) = self.selected.clone() {
            self.drafts.insert(
                key,
                Draft {
                    text: read(self.control(ANSWER)),
                    selected: self.selected_options(),
                },
            );
        }
    }
    fn display(&self) {
        let pending = self
            .pending
            .iter()
            .find(|p| Some(&p.key) == self.selected.as_ref());
        self.text(
            DETAILS,
            &pending
                .map(Pending::details)
                .unwrap_or_else(|| "没有待处理请求".into()),
        );
        unsafe {
            SendMessageW(self.control(OPTIONS), LB_RESETCONTENT, 0, 0);
        }
        if let Some(pending) = pending {
            for option in pending.options() {
                unsafe {
                    SendMessageW(
                        self.control(OPTIONS),
                        LB_ADDSTRING,
                        0,
                        wide(&option).as_ptr() as isize,
                    );
                }
            }
        }
        let draft = self.selected.as_ref().and_then(|key| self.drafts.get(key));
        self.text(ANSWER, draft.map_or("", |draft| draft.text.as_str()));
        if let Some(draft) = draft {
            for &index in &draft.selected {
                unsafe {
                    SendMessageW(self.control(OPTIONS), LB_SETSEL, 1, index as isize);
                }
            }
        }
        self.text(
            STATUS,
            if !self.connected {
                "连接已断开，不能提交"
            } else {
                pending.map_or("可关闭此窗口，不影响聊天", |p| {
                    if p.submitting {
                        "正在提交，请勿重复操作…"
                    } else if p.error.is_some() {
                        "提交失败，完整错误见上方详情；请检查后重试。"
                    } else if p.key.question {
                        "选择答案或填写补充内容后，点击“提交上述答案”发给智能助手。"
                    } else {
                        "“允许本次操作”只允许上方这一项请求；“不允许”会阻止本次操作。"
                    }
                })
            },
        );
        let question = pending.is_some_and(|p| p.key.question);
        let approval = pending.is_some_and(|p| !p.key.question);
        let enabled = self.connected && pending.is_some_and(|p| !p.submitting);
        unsafe {
            for id in [APPROVE, REJECT] {
                ShowWindow(self.control(id), if approval { SW_SHOW } else { SW_HIDE });
                EnableWindow(self.control(id), (enabled && approval) as i32);
            }
            for id in [SUBMIT, OPTIONS, ANSWER] {
                ShowWindow(self.control(id), if question { SW_SHOW } else { SW_HIDE });
                EnableWindow(self.control(id), (enabled && question) as i32);
            }
        }
    }
    fn submit(&mut self, button: usize) {
        let Some(pending) = self
            .pending
            .iter()
            .find(|p| Some(&p.key) == self.selected.as_ref())
        else {
            return;
        };
        if pending.submitting || !self.connected {
            return;
        }
        let answer = match (pending.key.question, button) {
            (false, APPROVE) => Ok("approve".into()),
            (false, REJECT) => Ok("reject".into()),
            (true, SUBMIT) => pending.answer(&self.selected_options(), &read(self.control(ANSWER))),
            _ => return,
        };
        match answer {
            Ok(answer) => {
                let key = pending.key.clone();
                self.save_draft();
                if self
                    .actions
                    .send(Action {
                        generation: self.generation,
                        key: key.clone(),
                        answer,
                    })
                    .is_ok()
                {
                    if let Some(p) = self.pending.iter_mut().find(|p| p.key == key) {
                        p.submitting = true;
                    }
                    self.display();
                } else {
                    self.text(STATUS, "交互通道已关闭");
                }
            }
            Err(error) => self.text(STATUS, &error),
        }
    }
}

impl InteractionWindow {
    pub fn new(owner: HWND) -> Result<Self, String> {
        let (actions, receive) = mpsc::channel();
        let mut state = Box::new(State {
            controls: Vec::new(),
            style: unsafe { crate::ui::dialog_style::SubwindowStyle::new() },
            pending: Vec::new(),
            selected: None,
            drafts: HashMap::new(),
            generation: 0,
            revision: u64::MAX,
            connected: true,
            actions,
        });
        let _guard = Guard::enter().ok_or("交互窗口正在更新")?;
        let hwnd = unsafe {
            let instance = GetModuleHandleW(null());
            let class = wide("miniQ.Win7.Interactions");
            let registration = WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: (COLOR_WINDOW + 1) as _,
                lpszClassName: class.as_ptr(),
                ..std::mem::zeroed()
            };
            RegisterClassW(&registration);
            CreateWindowExW(
                WS_EX_CONTROLPARENT,
                class.as_ptr(),
                wide("待处理审批与问题").as_ptr(),
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                880,
                760,
                owner,
                null_mut(),
                instance,
                (&mut *state as *mut State).cast(),
            )
        };
        if hwnd.is_null() {
            return Err("无法创建交互窗口".into());
        }
        if !unsafe { create_controls(hwnd, &mut state) } {
            unsafe {
                DestroyWindow(hwnd);
            }
            return Err("无法创建交互控件".into());
        }
        Ok(Self {
            hwnd,
            state,
            actions: receive,
        })
    }
    pub fn sync(&mut self, model: &SessionInteraction, connected: bool) {
        let Some(_guard) = Guard::enter() else {
            return;
        };
        if self.state.revision == model.revision && self.state.connected == connected {
            return;
        }
        if self.state.generation != model.generation {
            self.state.drafts.clear();
            self.state.selected = None;
        } else {
            self.state.save_draft();
        }
        let newly_pending = model
            .pending
            .iter()
            .any(|p| !self.state.pending.iter().any(|old| old.key == p.key));
        self.state.generation = model.generation;
        self.state.revision = model.revision;
        self.state.connected = connected;
        self.state.pending = model.pending.clone();
        self.state
            .drafts
            .retain(|key, _| model.pending.iter().any(|p| &p.key == key));
        if !model
            .pending
            .iter()
            .any(|p| Some(&p.key) == self.state.selected.as_ref())
        {
            self.state.selected = model.pending.first().map(|p| p.key.clone());
        }
        unsafe {
            SendMessageW(self.state.control(REQUESTS), LB_RESETCONTENT, 0, 0);
            for (index, pending) in model.pending.iter().enumerate() {
                SendMessageW(
                    self.state.control(REQUESTS),
                    LB_ADDSTRING,
                    0,
                    wide(&pending.title()).as_ptr() as isize,
                );
                if Some(&pending.key) == self.state.selected.as_ref() {
                    SendMessageW(self.state.control(REQUESTS), LB_SETCURSEL, index, 0);
                }
            }
        }
        self.state.display();
        if connected && model.pending.is_empty() && !model.feedback.is_empty() {
            self.state.text(STATUS, &model.feedback);
        }
        if newly_pending {
            self.show();
        }
    }
    pub fn show(&self) {
        unsafe {
            ShowWindow(self.hwnd, SW_SHOW);
            SetForegroundWindow(self.hwnd);
        }
    }
    pub fn route(&self, message: &MSG) -> bool {
        unsafe { IsDialogMessageW(self.hwnd, message) != 0 }
    }
}
impl Drop for InteractionWindow {
    fn drop(&mut self) {
        unsafe {
            if IsWindow(self.hwnd) != 0 {
                DestroyWindow(self.hwnd);
            }
        }
    }
}

unsafe fn create_controls(hwnd: HWND, state: &mut State) -> bool {
    let base = WS_CHILD | WS_VISIBLE | WS_TABSTOP | WS_BORDER;
    let edit = base
        | WS_VSCROLL
        | WS_HSCROLL
        | ES_MULTILINE as u32
        | ES_AUTOVSCROLL as u32
        | ES_AUTOHSCROLL as u32;
    for (id, class, title, style) in [
        (
            REQUESTS,
            "LISTBOX",
            "",
            base | WS_VSCROLL | LBS_NOTIFY as u32,
        ),
        (DETAILS, "EDIT", "", edit | ES_READONLY as u32),
        (
            OPTIONS,
            "LISTBOX",
            "",
            base | WS_VSCROLL | WS_HSCROLL | LBS_EXTENDEDSEL as u32,
        ),
        (ANSWER, "EDIT", "", edit | ES_WANTRETURN as u32),
        (APPROVE, "BUTTON", "允许本次操作", base),
        (REJECT, "BUTTON", "不允许", base),
        (SUBMIT, "BUTTON", "提交上述答案", base),
        (STATUS, "STATIC", "", WS_CHILD | WS_VISIBLE),
    ] {
        let child = CreateWindowExW(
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
        if child.is_null() {
            return false;
        }
        if class == "BUTTON" {
            state.style.style_button(child);
        } else {
            state.style.apply_font(child);
        }
        if class == "EDIT" {
            if !super::text_edit::install(child) {
                return false;
            }
            SendMessageW(child, EM_SETLIMITTEXT, 0x7fff_fffe, 0);
        }
        // Horizontal scrolling keeps even long option labels accessible.
        if id == OPTIONS {
            SendMessageW(child, LB_SETHORIZONTALEXTENT, 32000, 0);
        }
        state.controls.push((id, child));
    }
    resize(hwnd, state);
    state.display();
    true
}
unsafe fn resize(hwnd: HWND, state: &State) {
    let mut rect = std::mem::zeroed();
    GetClientRect(hwnd, &mut rect);
    let w = rect.right.max(640);
    let h = rect.bottom.max(540);
    for (id, x, y, width, height) in [
        (REQUESTS, 12, 12, 190, h - 24),
        (DETAILS, 214, 12, w - 226, h - 328),
        (OPTIONS, 214, h - 304, w - 226, 100),
        (ANSWER, 214, h - 192, w - 226, 80),
        (APPROVE, 214, h - 100, 130, 30),
        (REJECT, 356, h - 100, 100, 30),
        (SUBMIT, 214, h - 100, 130, 30),
        (STATUS, 214, h - 58, w - 226, 48),
    ] {
        MoveWindow(state.control(id), x, y, width, height, 1);
    }
}
unsafe extern "system" fn procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE {
        SetWindowLongPtrW(
            hwnd,
            GWLP_USERDATA,
            (*(lparam as *const CREATESTRUCTW)).lpCreateParams as isize,
        );
    }
    if message == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
    }
    if message == WM_CLOSE {
        ShowWindow(hwnd, SW_HIDE);
        return 0;
    }
    if matches!(
        message,
        WM_ERASEBKGND | WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX | WM_DRAWITEM
    ) {
        if let Some(state) = (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State).as_ref() {
            return match message {
                WM_ERASEBKGND => state.style.erase(wparam, hwnd),
                WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
                    state.style.color(message, wparam)
                }
                WM_DRAWITEM => state.style.draw_item(lparam, &[APPROVE, SUBMIT], &[REJECT]),
                _ => DefWindowProcW(hwnd, message, wparam, lparam),
            };
        }
    }
    if !matches!(message, WM_COMMAND | WM_SIZE | WM_GETMINMAXINFO) {
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    let Some(_guard) = Guard::enter() else {
        return DefWindowProcW(hwnd, message, wparam, lparam);
    };
    let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut State;
    let Some(state) = pointer.as_mut() else {
        return DefWindowProcW(hwnd, message, wparam, lparam);
    };
    match message {
        WM_SIZE => resize(hwnd, state),
        WM_GETMINMAXINFO => {
            let info = &mut *(lparam as *mut MINMAXINFO);
            info.ptMinTrackSize.x = 700;
            info.ptMinTrackSize.y = 620;
        }
        WM_COMMAND => {
            let id = wparam & 0xffff;
            if id == REQUESTS && wparam >> 16 == LBN_SELCHANGE as usize {
                state.save_draft();
                let index = SendMessageW(state.control(REQUESTS), LB_GETCURSEL, 0, 0);
                state.selected = state.pending.get(index as usize).map(|p| p.key.clone());
                state.display();
            } else if wparam >> 16 == BN_CLICKED as usize {
                state.submit(id);
            }
        }
        _ => {}
    }
    0
}

#[cfg(test)]
#[path = "interaction_tests.rs"]
mod tests;
