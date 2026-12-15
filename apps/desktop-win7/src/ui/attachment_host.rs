use super::{
    attachments::{Action, AttachmentWindow, Row},
    read_control, Window, STATUS,
};
use crate::attachments::{
    clipboard::{self, Block, Snapshot},
    lifecycle::{CopyState, CopyTicket, Pending, Prepared, Ticket},
    Drafts,
};
use std::{
    path::PathBuf,
    sync::{mpsc, Arc, Mutex},
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
    Graphics::Gdi::ClientToScreen,
    UI::{
        Controls::{EM_CANUNDO, EM_GETSEL, EM_SETSEL},
        Input::KeyboardAndMouse::{
            GetFocus, GetKeyState, VK_CONTROL, VK_INSERT, VK_MENU, VK_RETURN, VK_SHIFT,
        },
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
        WindowsAndMessaging::*,
    },
};

const PASTE_STATUS: &str = "正在准备粘贴附件（不会自动发送）…";

const EDIT_MENU_FIRST: usize = 0x7100;
const EDIT_MENU_LAST: usize = EDIT_MENU_FIRST + 5;

fn edit_menu_message(command: usize) -> Option<(u32, WPARAM, LPARAM)> {
    Some(match command.checked_sub(EDIT_MENU_FIRST)? {
        0 => (WM_UNDO, 0, 0),
        1 => (WM_CUT, 0, 0),
        2 => (WM_COPY, 0, 0),
        3 => (WM_PASTE, 0, 0),
        4 => (WM_CLEAR, 0, 0),
        5 => (EM_SETSEL, 0, -1),
        _ => return None,
    })
}

unsafe fn editor_menu(hwnd: HWND, position: LPARAM) {
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }
    let editable = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & ES_READONLY as u32 == 0;
    let (mut start, mut end) = (0u32, 0u32);
    SendMessageW(
        hwnd,
        EM_GETSEL,
        (&mut start as *mut u32) as WPARAM,
        (&mut end as *mut u32) as LPARAM,
    );
    let selected = start != end;
    for (offset, label, enabled) in [
        (
            0,
            "撤销",
            editable && SendMessageW(hwnd, EM_CANUNDO, 0, 0) != 0,
        ),
        (1, "剪切", editable && selected),
        (2, "复制", selected),
        (3, "粘贴", editable && clipboard::can_paste()),
        (4, "删除", editable && selected),
        (5, "全选", GetWindowTextLengthW(hwnd) > 0),
    ] {
        AppendMenuW(
            menu,
            MF_STRING | if enabled { MF_ENABLED } else { MF_GRAYED },
            EDIT_MENU_FIRST + offset,
            super::wide(label).as_ptr(),
        );
    }
    let point = if position == -1 {
        let mut point = POINT { x: 0, y: 0 };
        if GetFocus() == hwnd {
            GetCaretPos(&mut point);
        }
        ClientToScreen(hwnd, &mut point);
        point
    } else {
        POINT {
            x: position as i16 as i32,
            y: (position >> 16) as i16 as i32,
        }
    };
    TrackPopupMenu(
        menu,
        TPM_RIGHTBUTTON,
        point.x,
        point.y,
        0,
        hwnd,
        std::ptr::null(),
    );
    DestroyMenu(menu);
}

type Paste = (Option<String>, Result<Snapshot, String>, Option<Ticket>);
struct PasteTarget {
    sender: mpsc::Sender<Paste>,
    session: Arc<Mutex<Option<String>>>,
    capture: fn(HWND) -> Result<Option<Snapshot>, String>,
    pending: Pending,
}

enum Job {
    Draft(String, Result<Prepared, String>, Ticket),
    Copy(String, CopyTicket, Result<Vec<Block>, String>),
    Preview(String, Result<crate::preview::Prepared, String>),
}
pub(super) struct Host {
    pub drafts: Drafts,
    pub pending: Pending,
    copying: CopyState,
    choosing: bool,
    window: Option<AttachmentWindow>,
    actions: mpsc::Sender<Action>,
    receive: mpsc::Receiver<Action>,
    pasted: mpsc::Sender<Paste>,
    paste_receive: mpsc::Receiver<Paste>,
    pub session: Arc<Mutex<Option<String>>>,
    jobs: mpsc::Sender<Job>,
    completed: mpsc::Receiver<Job>,
}
impl Default for Host {
    fn default() -> Self {
        let (actions, receive) = mpsc::channel();
        let (pasted, paste_receive) = mpsc::channel();
        let (jobs, completed) = mpsc::channel();
        Self {
            drafts: Drafts::default(),
            pending: Pending::default(),
            copying: CopyState::default(),
            choosing: false,
            window: None,
            actions,
            receive,
            pasted,
            paste_receive,
            jobs,
            completed,
            session: Arc::new(Mutex::new(None)),
        }
    }
}
impl Host {
    pub(super) fn discard_session(&mut self, id: &str) {
        let (ids, _) = self.drafts.snapshot(id);
        self.drafts.remove(id, &ids);
    }
    pub(super) fn route(&self, message: &MSG) -> bool {
        self.window
            .as_ref()
            .is_some_and(|window| window.route(message))
    }
}

impl Window {
    pub(super) fn complete_draft(
        &mut self,
        session: String,
        result: Result<Prepared, String>,
    ) -> Result<(), String> {
        if !self.sessions.alive(&session) {
            return Ok(());
        }
        result.map(|items| self.attachments.drafts.add_prepared(session, items))
    }
    pub(super) fn show_attachments(&mut self, hwnd: HWND) {
        if let Some(window) = &self.attachments.window {
            window.reveal();
        } else {
            match AttachmentWindow::show(hwnd, self.attachments.actions.clone()) {
                Ok(window) => self.attachments.window = Some(window),
                Err(error) => self.status(&error),
            }
        }
        self.update_attachments();
    }
    pub(super) fn update_attachments(&mut self) {
        let mut rows = vec![];
        if let Some(session) = &self.model.active_session {
            for item in self.attachments.drafts.items(session) {
                rows.push(Row {
                    label: format!("草稿 · {} · {}", item.attachment.name, item.attachment.path),
                    attachment: item.attachment.clone(),
                    draft: Some(item.id),
                });
            }
            for (label, messages) in [
                ("历史", &self.model.messages),
                ("排队", &self.interactions.queue),
            ] {
                for message in messages {
                    for attachment in crate::attachments::from_message(message) {
                        rows.push(Row {
                            label: format!("{label} · {} · {}", attachment.name, attachment.path),
                            attachment,
                            draft: None,
                        });
                    }
                }
            }
        }
        if let Some(window) = &mut self.attachments.window {
            window.update(self.model.active_session.clone(), rows);
        }
    }
    pub(super) fn poll_attachments(&mut self, hwnd: HWND) {
        while let Ok((session, result, ticket)) = self.attachments.paste_receive.try_recv() {
            match (session, result, ticket) {
                (Some(session), Ok(snapshot), Some(ticket)) => {
                    if !self.sessions.alive(&session) {
                        continue;
                    }
                    let notify = self.attachments.jobs.clone();
                    self.runtime.spawn_blocking(move || {
                        let _ = notify.send(Job::Draft(session, snapshot.prepare(), ticket));
                    });
                    self.status(PASTE_STATUS);
                    self.show_attachments(hwnd);
                }
                (_, Err(error), _) => self.status(&error),
                _ => self.status("请先选择会话，再粘贴附件"),
            }
        }
        let mut selected_this_poll = false;
        while let Ok(action) = self.attachments.receive.try_recv() {
            let notify = self.attachments.jobs.clone();
            match action {
                Action::Add(session) => {
                    if !self.sessions.alive(&session) {
                        continue;
                    }
                    if self.attachments.choosing || selected_this_poll {
                        continue;
                    }
                    selected_this_poll = true;
                    self.attachments.choosing = true;
                    let ticket = self.attachments.pending.begin(&session);
                    let selected = choose_files(hwnd);
                    self.attachments.choosing = false;
                    match selected {
                        Ok(paths) if !paths.is_empty() => {
                            self.runtime.spawn_blocking(move || {
                                let result =
                                    crate::attachments::validate_files(paths).map(Prepared::from);
                                let _ = notify.send(Job::Draft(session, result, ticket));
                            });
                        }
                        Err(error) => self.status(&error),
                        _ => {}
                    }
                }
                Action::Remove(session, id) => self.attachments.drafts.remove(&session, &[id]),
                Action::Copy(session, attachment, image, sequence) => {
                    if !self.sessions.alive(&session) {
                        continue;
                    }
                    let ticket = self.attachments.copying.begin(sequence);
                    self.runtime.spawn_blocking(move || {
                        let _ = notify.send(Job::Copy(
                            session,
                            ticket,
                            clipboard::prepare_copy(&[attachment.path], image),
                        ));
                    });
                }
                Action::Preview(session, attachment) => {
                    if !self.sessions.alive(&session) {
                        continue;
                    }
                    self.runtime.spawn_blocking(move || {
                        let _ = notify.send(Job::Preview(
                            session,
                            crate::preview::prepare_path(PathBuf::from(attachment.path)),
                        ));
                    });
                }
            }
        }
        while let Ok(job) = self.attachments.completed.try_recv() {
            let result = match job {
                Job::Draft(session, result, ticket) => {
                    let result = self.complete_draft(session.clone(), result);
                    drop(ticket);
                    if result.is_ok()
                        && should_restore_paste_status(
                            self.model.active_session.as_deref(),
                            &session,
                            self.attachments.pending.busy(&session),
                            &read_control(self.control(STATUS)),
                        )
                    {
                        self.status(&self.interactions.summary());
                    }
                    result
                }
                Job::Copy(session, ticket, result) => {
                    if !self.sessions.alive(&session) {
                        continue;
                    }
                    result.and_then(|blocks| {
                        clipboard::publish(hwnd, blocks, &self.attachments.copying, ticket)
                    })
                }
                Job::Preview(session, result) => {
                    if !self.sessions.alive(&session) {
                        continue;
                    }
                    let attachment_window =
                        self.attachments.window.as_ref().map(AttachmentWindow::hwnd);
                    let owner = preview_owner(hwnd, attachment_window);
                    result.and_then(|prepared| crate::preview::open_prepared(owner, prepared))
                }
            };
            if let Err(error) = result {
                self.status(&error);
            }
        }
        self.update_attachments();
    }
}

fn preview_owner(main: HWND, attachment: Option<HWND>) -> HWND {
    attachment
        .filter(|owner| unsafe { IsWindow(*owner) != 0 && IsWindowVisible(*owner) != 0 })
        .unwrap_or(main)
}

fn should_restore_paste_status(
    active_session: Option<&str>,
    completed_session: &str,
    still_preparing: bool,
    displayed_status: &str,
) -> bool {
    active_session == Some(completed_session)
        && !still_preparing
        && displayed_status == PASTE_STATUS
}

pub(super) unsafe fn subclass(editor: HWND, host: &Host) -> bool {
    let sender = Box::into_raw(Box::new(PasteTarget {
        sender: host.pasted.clone(),
        session: host.session.clone(),
        capture: clipboard::capture,
        pending: host.pending.clone(),
    }));
    if SetWindowSubclass(editor, Some(editor_proc), 1, sender as usize) == 0 {
        drop(Box::from_raw(sender));
        return false;
    }
    true
}
unsafe extern "system" fn editor_proc(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    data: usize,
) -> LRESULT {
    if message == WM_NCDESTROY {
        RemoveWindowSubclass(hwnd, Some(editor_proc), id);
        drop(Box::from_raw(data as *mut PasteTarget));
    } else if message == WM_CONTEXTMENU {
        editor_menu(hwnd, lp);
        return 0;
    } else if message == WM_COMMAND && lp == 0 && (EDIT_MENU_FIRST..=EDIT_MENU_LAST).contains(&wp) {
        if let Some((message, wp, lp)) = edit_menu_message(wp) {
            SendMessageW(hwnd, message, wp, lp);
        }
        return 0;
    } else if message == WM_KEYDOWN
        && wp == VK_RETURN as usize
        && GetKeyState(VK_CONTROL as i32) < 0
        && GetKeyState(VK_MENU as i32) >= 0
    {
        let parent = GetParent(hwnd);
        if !parent.is_null() {
            PostMessageW(parent, WM_COMMAND, crate::ui::layout::SEND, 0);
        }
        return 0;
    } else if message == WM_CHAR
        && wp == 10
        && GetKeyState(VK_CONTROL as i32) < 0
        && GetKeyState(VK_MENU as i32) >= 0
    {
        return 0;
    } else if message == WM_KEYDOWN
        && wp == VK_INSERT as usize
        && GetKeyState(VK_SHIFT as i32) < 0
        && GetKeyState(VK_MENU as i32) >= 0
    {
        SendMessageW(hwnd, WM_PASTE, 0, 0);
        return 0;
    } else if message == WM_PASTE {
        if GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & ES_READONLY as u32 != 0 {
            return 0;
        }
        let target = &*(data as *const PasteTarget);
        let session = target.session.lock().ok().and_then(|v| v.clone());
        let sender = target.sender.clone();
        let capture = target.capture;
        let ticket = session
            .as_deref()
            .map(|session| target.pending.begin(session));
        match capture(hwnd) {
            Ok(None) => {}
            result => {
                let result = result.and_then(|v| v.ok_or_else(|| "剪贴板没有附件".into()));
                let _ = sender.send((session, result, ticket));
                return 0;
            }
        }
    }
    DefSubclassProc(hwnd, message, wp, lp)
}

fn file_dialog(
    owner: HWND,
    buffer: &mut [u16],
) -> windows_sys::Win32::UI::Controls::Dialogs::OPENFILENAMEW {
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        lpstrFile: buffer.as_mut_ptr(),
        nMaxFile: buffer.len() as u32,
        Flags: OFN_EXPLORER
            | OFN_ALLOWMULTISELECT
            | OFN_FILEMUSTEXIST
            | OFN_PATHMUSTEXIST
            | OFN_NOCHANGEDIR,
        ..Default::default()
    }
}
fn choose_files(owner: HWND) -> Result<Vec<PathBuf>, String> {
    use windows_sys::Win32::UI::Controls::Dialogs::*;
    if owner.is_null() {
        return Err("文件选择器需要有效的所属窗口".into());
    }
    let mut buffer = vec![0u16; 1024 * 1024];
    let mut dialog = file_dialog(owner, &mut buffer);
    if unsafe { GetOpenFileNameW(&mut dialog) } == 0 {
        let error = unsafe { CommDlgExtendedError() };
        return if error == 0 {
            Ok(vec![])
        } else {
            Err(format!("选择文件失败（未添加任何文件）：0x{error:08X}"))
        };
    }
    let mut parts = vec![];
    for part in buffer.split(|v| *v == 0) {
        if part.is_empty() {
            break;
        }
        parts.push(String::from_utf16(part).map_err(|_| "文件路径 UTF-16 无效")?);
    }
    if parts.len() == 1 {
        return Ok(vec![PathBuf::from(&parts[0])]);
    }
    let directory = parts.first().ok_or("文件选择为空")?;
    Ok(parts[1..]
        .iter()
        .map(|name| PathBuf::from(directory).join(name))
        .collect())
}

#[cfg(test)]
#[path = "attachment_tests.rs"]
mod tests;
