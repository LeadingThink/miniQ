use crate::attachments::Attachment;
use std::{
    ptr::{null, null_mut},
    sync::mpsc,
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    Graphics::Gdi::{GetSysColorBrush, COLOR_WINDOW},
    System::LibraryLoader::GetModuleHandleW,
    UI::WindowsAndMessaging::*,
};

pub(super) enum Action {
    Add(String),
    Remove(String, u64),
    Preview(String, Attachment),
    Copy(String, Attachment, bool, u32),
}
#[derive(Clone)]
pub(super) struct Row {
    pub label: String,
    pub attachment: Attachment,
    pub draft: Option<u64>,
}
struct State {
    list: HWND,
    style: crate::ui::dialog_style::SubwindowStyle,
    rows: Vec<Row>,
    actions: mpsc::Sender<Action>,
    session: Option<String>,
}
pub(super) struct AttachmentWindow {
    hwnd: HWND,
    state: Box<State>,
}
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn action_row(index: LRESULT, count: usize, preview: bool) -> Option<usize> {
    if index == LB_ERR as LRESULT && preview && count == 1 {
        return Some(0);
    }
    usize::try_from(index).ok().filter(|index| *index < count)
}

impl AttachmentWindow {
    pub fn show(owner: HWND, actions: mpsc::Sender<Action>) -> Result<Self, String> {
        unsafe {
            let class = wide("miniQ.Win7.Attachments");
            let instance = GetModuleHandleW(null());
            let mut existing = WNDCLASSW::default();
            if GetClassInfoW(instance, class.as_ptr(), &mut existing) == 0 {
                let spec = WNDCLASSW {
                    style: CS_HREDRAW | CS_VREDRAW,
                    lpfnWndProc: Some(procedure),
                    hInstance: instance,
                    hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                    hbrBackground: GetSysColorBrush(COLOR_WINDOW),
                    lpszClassName: class.as_ptr(),
                    ..Default::default()
                };
                if RegisterClassW(&spec) == 0 {
                    return Err("注册附件窗口失败".into());
                }
            }
            let mut state = Box::new(State {
                list: null_mut(),
                style: crate::ui::dialog_style::SubwindowStyle::new(),
                rows: vec![],
                actions,
                session: None,
            });
            let hwnd = CreateWindowExW(
                0,
                class.as_ptr(),
                wide("附件 · 草稿 / 历史 / 排队").as_ptr(),
                WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                850,
                520,
                owner,
                null_mut(),
                instance,
                (&mut *state as *mut State).cast(),
            );
            if hwnd.is_null() {
                return Err("创建附件窗口失败".into());
            }
            state.list = CreateWindowExW(
                WS_EX_CLIENTEDGE,
                wide("LISTBOX").as_ptr(),
                null(),
                WS_CHILD
                    | WS_VISIBLE
                    | WS_TABSTOP
                    | WS_VSCROLL
                    | WS_HSCROLL
                    | LBS_NOINTEGRALHEIGHT as u32,
                10,
                10,
                800,
                370,
                hwnd,
                1usize as _,
                instance,
                null(),
            );
            for (id, label) in [
                (2, "添加文件"),
                (3, "移除草稿"),
                (4, "预览"),
                (5, "复制文件"),
                (6, "复制图片"),
            ] {
                let button = CreateWindowExW(
                    0,
                    wide("BUTTON").as_ptr(),
                    wide(label).as_ptr(),
                    WS_CHILD | WS_VISIBLE | WS_TABSTOP,
                    10 + (id - 2) * 145,
                    395,
                    135,
                    32,
                    hwnd,
                    id as usize as _,
                    instance,
                    null(),
                );
                if !button.is_null() {
                    state.style.style_button(button);
                }
            }
            if !state.list.is_null() {
                state.style.apply_font(state.list);
            }
            if state.list.is_null() {
                DestroyWindow(hwnd);
                return Err("创建附件列表失败".into());
            }
            ShowWindow(hwnd, SW_SHOW);
            Ok(Self { hwnd, state })
        }
    }
    pub fn update(&mut self, session: Option<String>, rows: Vec<Row>) {
        self.state.session = session;
        if self
            .state
            .rows
            .iter()
            .map(|r| (&r.label, r.draft))
            .eq(rows.iter().map(|r| (&r.label, r.draft)))
        {
            return;
        }
        unsafe {
            let selected = SendMessageW(self.state.list, LB_GETCURSEL, 0, 0);
            SendMessageW(self.state.list, LB_RESETCONTENT, 0, 0);
            for row in &rows {
                SendMessageW(
                    self.state.list,
                    LB_ADDSTRING,
                    0,
                    wide(&row.label).as_ptr() as isize,
                );
            }
            SendMessageW(
                self.state.list,
                LB_SETHORIZONTALEXTENT,
                rows.iter()
                    .map(|r| r.label.encode_utf16().count() * 18)
                    .max()
                    .unwrap_or(0),
                0,
            );
            if selected >= 0 {
                SendMessageW(self.state.list, LB_SETCURSEL, selected as usize, 0);
            }
        }
        self.state.rows = rows;
    }
    pub fn reveal(&self) {
        unsafe {
            ShowWindow(self.hwnd, SW_SHOW);
            SetForegroundWindow(self.hwnd);
        }
    }
    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }
    pub fn route(&self, message: &MSG) -> bool {
        unsafe { IsDialogMessageW(self.hwnd, message) != 0 }
    }
    #[cfg(test)]
    pub fn test_select_and_command(&self, id: i32) {
        self.test_select(0);
        self.test_click(id);
    }
    #[cfg(test)]
    pub fn test_select(&self, index: usize) {
        unsafe {
            assert_eq!(
                SendMessageW(self.state.list, LB_SETCURSEL, index, 0),
                index as isize
            );
        }
    }
    #[cfg(test)]
    pub fn test_click(&self, id: i32) {
        unsafe {
            let button = GetDlgItem(self.hwnd, id);
            assert!(!button.is_null());
            SendMessageW(button, BM_CLICK, 0, 0);
        }
    }
}
impl Drop for AttachmentWindow {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.hwnd);
        }
    }
}

#[cfg(test)]
#[test]
fn attachment_action_row_defaults_only_for_a_single_preview() {
    let unselected = LB_ERR as LRESULT;
    assert_eq!(action_row(unselected, 0, true), None);
    assert_eq!(action_row(unselected, 1, true), Some(0));
    assert_eq!(action_row(unselected, 1, false), None);
    assert_eq!(action_row(unselected, 2, true), None);
    assert_eq!(action_row(1, 2, true), Some(1));
    assert_eq!(action_row(2, 2, true), None);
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
    let pointer = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State;
    match message {
        WM_ERASEBKGND if !pointer.is_null() => (*pointer).style.erase(wparam, hwnd),
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX if !pointer.is_null() => {
            (*pointer).style.color(message, wparam)
        }
        WM_DRAWITEM if !pointer.is_null() => (*pointer).style.draw_item(lparam, &[2], &[3]),
        WM_CLOSE => {
            ShowWindow(hwnd, SW_HIDE);
            0
        }
        WM_COMMAND if !pointer.is_null() && (2..=6).contains(&(wparam & 0xffff)) => {
            let id = wparam & 0xffff;
            let sender = (*pointer).actions.clone();
            let session = (*pointer).session.clone();
            let action = if id == 2 {
                session.map(Action::Add)
            } else {
                let list = (*pointer).list;
                let index = SendMessageW(list, LB_GETCURSEL, 0, 0);
                let rows = &(*pointer).rows;
                let row = action_row(index, rows.len(), id == 4).map(|index| rows[index].clone());
                row.and_then(|row| match id {
                    3 => row
                        .draft
                        .and_then(|id| session.map(|session| Action::Remove(session, id))),
                    4 => session.map(|session| Action::Preview(session, row.attachment)),
                    5 | 6 => session.map(|session| {
                        Action::Copy(
                            session,
                            row.attachment,
                            id == 6,
                            crate::attachments::clipboard::sequence(),
                        )
                    }),
                    _ => None,
                })
            };
            if let Some(action) = action {
                let _ = sender.send(action);
            }
            0
        }
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}
