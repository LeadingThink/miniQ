//! Modeless skill library; RPC work stays off the Win32 thread.
use super::skill_layout::*;
use crate::{
    rpc::RpcClient,
    skills::{self, Operation, Outcome, Skill},
};
use std::{
    cell::Cell,
    ptr::{null, null_mut},
    sync::mpsc,
};
use tokio::{runtime::Handle, task::JoinHandle};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
    Graphics::Gdi::{
        GetSysColorBrush, RedrawWindow, COLOR_3DFACE, COLOR_WINDOW, RDW_INVALIDATE, RDW_NOERASE,
        RDW_UPDATENOW,
    },
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Input::KeyboardAndMouse::{EnableWindow, GetCapture, ReleaseCapture, SetCapture},
        WindowsAndMessaging::*,
    },
};
#[path = "skills_controls.rs"]
mod controls;

const WM_SKILL_SPLITTER_MOVED: u32 = WM_APP + 92;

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

pub(super) struct Invocation {
    pub session: String,
    pub prompt: String,
}
struct State {
    controls: Vec<(usize, HWND)>,
    style: crate::ui::dialog_style::SubwindowStyle,
    client: RpcClient,
    runtime: Handle,
    skills: Vec<Skill>,
    visible_indices: Vec<usize>,
    selected: Option<String>,
    list_width: i32,
    session: Option<String>,
    connected: bool,
    baseline: String,
    pending: Option<Operation>,
    task: Option<JoinHandle<()>>,
    sender: mpsc::Sender<Result<Outcome, String>>,
    replies: mpsc::Receiver<Result<Outcome, String>>,
    actions: mpsc::Sender<Invocation>,
    last_controls: Option<ControlState>,
}

impl State {
    fn control_state(&self) -> ControlState {
        let idle = self.connected && self.pending.is_none();
        let editable = self.selected().is_none_or(|skill| skill.source == "user");
        ControlState {
            idle,
            editable,
            can_distill: idle && self.session.is_some(),
            can_use: idle
                && self.session.is_some()
                && self.selected().is_some_and(|skill| skill.enabled),
            can_enable: idle && self.selected().is_some_and(|skill| !skill.enabled),
            can_disable: idle && self.selected().is_some_and(|skill| skill.enabled),
            can_rename: idle && self.selected().is_some_and(|skill| skill.source == "user"),
        }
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
        let text = text.replace('\0', "\\0");
        unsafe {
            SetWindowTextW(self.control(id), wide(&text).as_ptr());
        }
    }
    fn selected(&self) -> Option<&Skill> {
        self.skills
            .iter()
            .find(|skill| Some(&skill.meta.name) == self.selected.as_ref())
    }
    fn sync(&mut self) {
        let state = self.control_state();
        if !controls_changed(self.last_controls, state) {
            return;
        }
        self.last_controls = Some(state);
        unsafe {
            for id in [LIST, SEARCH, EDIT, REFRESH, IMPORT, IMPORT_FILE] {
                EnableWindow(self.control(id), state.idle as i32);
            }
            SendMessageW(
                self.control(EDIT),
                windows_sys::Win32::UI::Controls::EM_SETREADONLY,
                (!state.editable) as usize,
                0,
            );
            EnableWindow(self.control(SAVE), (state.idle && state.editable) as i32);
            EnableWindow(self.control(DISTILL), state.can_distill as i32);
            EnableWindow(self.control(USE), state.can_use as i32);
            EnableWindow(self.control(ENABLE), state.can_enable as i32);
            EnableWindow(self.control(DISABLE), state.can_disable as i32);
            EnableWindow(self.control(RENAME), state.can_rename as i32);
        }
    }
    fn start(&mut self, operation: Operation) {
        if self.pending.is_some() || !self.connected {
            return;
        }
        let label = match &operation {
            Operation::Distill(_) => "正在总结会话，请稍候；可以切回聊天，完成后在此检查并保存…",
            Operation::Save(_) => "正在保存到 miniQ 用户技能库…",
            Operation::Import(_) => "正在导入完整技能目录及配套文件…",
            _ => "正在读取技能…",
        };
        self.text(STATUS, label);
        let client = self.client.clone();
        let sender = self.sender.clone();
        let work = operation.clone();
        self.pending = Some(operation);
        self.task = Some(self.runtime.spawn(async move {
            let _ = sender.send(skills::execute(&client, work).await);
        }));
        self.sync();
    }
    fn render_list(&mut self) {
        unsafe {
            let list = self.control(LIST);
            let top_index = SendMessageW(list, LB_GETTOPINDEX, 0, 0).max(0) as usize;
            let query = read(self.control(SEARCH)).trim().to_lowercase();
            self.visible_indices = self
                .skills
                .iter()
                .enumerate()
                .filter(|(_, skill)| skills::matches_skill_query(skill, &query))
                .map(|(index, _)| index)
                .collect();
            SendMessageW(list, WM_SETREDRAW, 0, 0);
            SendMessageW(list, LB_RESETCONTENT, 0, 0);
            let mut extent = 0;
            for (visible_index, &index) in self.visible_indices.iter().enumerate() {
                let skill = &self.skills[index];
                let label = skill.label();
                extent = extent.max(label.encode_utf16().count() * 18);
                SendMessageW(list, LB_ADDSTRING, 0, wide(&label).as_ptr() as isize);
                if Some(&skill.meta.name) == self.selected.as_ref() {
                    SendMessageW(list, LB_SETCURSEL, visible_index, 0);
                }
            }
            SendMessageW(list, LB_SETTOPINDEX, top_index, 0);
            SendMessageW(list, LB_SETHORIZONTALEXTENT, extent, 0);
            SendMessageW(list, WM_SETREDRAW, 1, 0);
            RedrawWindow(
                list,
                std::ptr::null(),
                std::ptr::null_mut(),
                RDW_INVALIDATE | RDW_UPDATENOW | RDW_NOERASE,
            );
        }
    }
    fn poll(&mut self) {
        while let Ok(result) = self.replies.try_recv() {
            let operation = self.pending.take();
            self.task = None;
            match result {
                Err(error) => {
                    self.text(STATUS, &format!("操作失败：{error}；原草稿已保留"));
                    self.render_list();
                }
                Ok(Outcome::List(skills)) => {
                    self.skills = skills;
                    if self.selected().is_none() {
                        self.selected = None;
                    }
                    self.render_list();
                    self.text(
                        STATUS,
                        "技能库已刷新。选择技能查看；保存和导入的技能可跨项目调用。",
                    );
                }
                Ok(Outcome::Draft { content, origin }) => {
                    self.selected = match operation {
                        Some(Operation::Read(name)) => Some(name),
                        _ => None,
                    };
                    self.baseline = if self.selected.is_some() {
                        content.clone()
                    } else {
                        String::new()
                    };
                    self.text(EDIT, &content);
                    self.text(INFO, &origin);
                    self.render_list();
                    self.text(
                        STATUS,
                        "可编辑完整 SKILL.md；点击“保存到 miniQ”后才能跨项目复用。",
                    );
                }
                Ok(Outcome::Saved(saved)) => {
                    self.selected = Some(saved.name.clone());
                    self.baseline = read(self.control(EDIT));
                    self.text(
                        INFO,
                        &format!(
                            "已保存：{}\r\n{}\r\n用户技能库；可在任意项目的新会话中调用",
                            saved.name, saved.path
                        ),
                    );
                    self.start(Operation::List);
                }
                Ok(Outcome::Imported { imported, skills }) => {
                    self.selected = imported.first().map(|meta| meta.name.clone());
                    self.skills = skills;
                    self.render_list();
                    self.text(INFO, &format!("已导入：{}\r\n已复制技能目录及其中的模板、脚本和参考资料，可跨项目调用。", imported.iter().map(|meta| meta.name.as_str()).collect::<Vec<_>>().join("、")));
                    self.text(STATUS, "技能已导入并在列表中选中，可立即查看或调用。");
                }
                Ok(Outcome::Enabled) => self.start(Operation::List),
            }
            self.sync();
        }
    }
    fn can_replace(&self, hwnd: HWND) -> bool {
        let draft = read(self.control(EDIT));
        draft.is_empty()
            || draft == self.baseline
            || unsafe {
                MessageBoxW(
                    hwnd,
                    wide("当前草稿尚未保存，是否替换？").as_ptr(),
                    wide("技能草稿").as_ptr(),
                    MB_YESNO | MB_DEFBUTTON2,
                ) == IDYES
            }
    }
    fn command(&mut self, hwnd: HWND, wp: WPARAM) {
        if self.pending.is_some() || !self.connected {
            return;
        }
        let id = wp & 0xffff;
        if id == SEARCH && wp >> 16 == EN_CHANGE as usize {
            self.render_list();
            return;
        }
        if id == LIST && wp >> 16 == LBN_SELCHANGE as usize {
            let index = unsafe { SendMessageW(self.control(LIST), LB_GETCURSEL, 0, 0) };
            if let Some(&skill_index) = self.visible_indices.get(index as usize) {
                let skill_name = self.skills[skill_index].meta.name.clone();
                if self.can_replace(hwnd) {
                    self.start(Operation::Read(skill_name));
                } else {
                    self.render_list();
                }
            }
            return;
        }
        if wp >> 16 != BN_CLICKED as usize {
            return;
        }
        match id {
            REFRESH => self.start(Operation::List),
            SAVE => {
                let draft = read(self.control(EDIT));
                if let Some(skill) = self.selected() {
                    if skill.source != "user" {
                        self.text(
                            STATUS,
                            "内置或插件技能只供查看和调用；可通过导入技能目录保存用户副本",
                        );
                        return;
                    }
                    if let Ok((meta, _)) = miniq_skills::parse_skill_md(&draft) {
                        if meta.name != skill.meta.name {
                            self.text(STATUS, "编辑现有技能时请保留 name 标识，以保留配套文件；新技能请从会话总结生成");
                            return;
                        }
                    }
                }
                self.start(Operation::Save(draft));
            }
            DISTILL => {
                if let Some(session) = self.session.clone() {
                    if self.can_replace(hwnd) {
                        self.start(Operation::Distill(session));
                    }
                }
            }
            IMPORT | IMPORT_FILE => {
                let result = if id == IMPORT {
                    crate::preview::choose_directory(hwnd)
                } else {
                    controls::choose_skill_file(hwnd)
                };
                match result {
                    Ok(Some(path)) => match path.to_str() {
                        Some(path) => self.start(Operation::Import(path.into())),
                        None => self.text(STATUS, "路径编码无效，未导入任何文件"),
                    },
                    Err(error) => self.text(STATUS, &error),
                    _ => {}
                }
            }
            ENABLE => {
                if let Some(skill) = self.selected() {
                    if !skill.enabled {
                        self.start(Operation::Enable(skill.meta.name.clone(), true));
                    }
                }
            }
            DISABLE => {
                if let Some(skill) = self.selected() {
                    if skill.enabled {
                        self.start(Operation::Enable(skill.meta.name.clone(), false));
                    }
                }
            }
            RENAME => {
                let Some(skill) = self.selected().cloned() else {
                    return;
                };
                if skill.source != "user" {
                    self.text(STATUS, "内置、插件和项目技能不能直接重命名");
                    return;
                }
                let current = skill
                    .meta
                    .display_name
                    .as_deref()
                    .unwrap_or(&skill.meta.name);
                match controls::prompt_skill_name(hwnd, current) {
                    Ok(Some(name)) => {
                        let draft = read(self.control(EDIT));
                        match skills::rename_display_name(&draft, &name) {
                            Ok(content) => self.start(Operation::Save(content)),
                            Err(error) => self.text(STATUS, &error),
                        }
                    }
                    Ok(None) => {}
                    Err(error) => self.text(STATUS, &error),
                }
            }
            USE => {
                if let (Some(skill), Some(session)) = (self.selected(), self.session.clone()) {
                    if let Ok(prompt) = skill.invocation() {
                        let _ = self.actions.send(Invocation { session, prompt });
                        self.text(STATUS, "已插入会话输入框，请补充本次需求后发送。");
                    }
                }
            }
            _ => {}
        }
    }
}

pub(super) struct SkillWindow {
    hwnd: HWND,
    state: Box<State>,
    pub actions: mpsc::Receiver<Invocation>,
}
impl SkillWindow {
    pub fn new(owner: HWND, client: RpcClient, runtime: Handle) -> Result<Self, String> {
        let (sender, replies) = mpsc::channel();
        let (actions, receive) = mpsc::channel();
        let mut state = Box::new(State {
            controls: vec![],
            style: unsafe { crate::ui::dialog_style::SubwindowStyle::new() },
            client,
            runtime,
            skills: vec![],
            visible_indices: vec![],
            selected: None,
            list_width: 240,
            session: None,
            connected: true,
            baseline: String::new(),
            pending: None,
            task: None,
            sender,
            replies,
            actions,
            last_controls: None,
        });
        let _guard = Guard::enter().ok_or("技能窗口正在更新")?;
        let hwnd = unsafe {
            let instance = GetModuleHandleW(null());
            let class = wide("miniQ.Win7.Skills");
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
                wide("miniQ 技能库 · 保存后可跨项目调用").as_ptr(),
                WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                1000,
                760,
                owner,
                null_mut(),
                instance,
                (&mut *state as *mut State).cast(),
            )
        };
        if hwnd.is_null() {
            return Err("无法创建技能窗口".into());
        }
        if !unsafe { controls::create(hwnd, &mut state) } {
            unsafe {
                DestroyWindow(hwnd);
            }
            return Err("无法创建技能控件".into());
        }
        state.start(Operation::List);
        Ok(Self {
            hwnd,
            state,
            actions: receive,
        })
    }
    pub fn sync(&mut self, session: Option<String>, connected: bool) {
        let Some(_guard) = Guard::enter() else {
            return;
        };
        self.state.session = session;
        self.state.connected = connected;
        self.state.poll();
        self.state.sync();
        if !connected {
            self.state
                .text(STATUS, "后台连接已断开，草稿已保留；请重启后重试");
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
impl Drop for SkillWindow {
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
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}
fn read(hwnd: HWND) -> String {
    unsafe {
        let mut buffer = vec![0u16; GetWindowTextLengthW(hwnd).max(0) as usize + 1];
        let length = GetWindowTextW(hwnd, buffer.as_mut_ptr(), buffer.len() as i32).max(0) as usize;
        String::from_utf16_lossy(&buffer[..length])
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
                WM_DRAWITEM => state.style.draw_item(lp, &[SAVE, USE], &[]),
                _ => DefWindowProcW(hwnd, msg, wp, lp),
            };
        }
    }
    if !matches!(
        msg,
        WM_COMMAND | WM_SIZE | WM_GETMINMAXINFO | WM_SKILL_SPLITTER_MOVED
    ) {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    let Some(_guard) = Guard::enter() else {
        return DefWindowProcW(hwnd, msg, wp, lp);
    };
    let Some(state) = (GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut State).as_mut() else {
        return DefWindowProcW(hwnd, msg, wp, lp);
    };
    match msg {
        WM_COMMAND => state.command(hwnd, wp),
        WM_SIZE => controls::resize(hwnd, state),
        WM_SKILL_SPLITTER_MOVED => {
            state.list_width = (state.list_width + lp as i32).max(0);
            controls::resize(hwnd, state);
        }
        WM_GETMINMAXINFO => {
            let info = &mut *(lp as *mut MINMAXINFO);
            info.ptMinTrackSize.x = 900;
            info.ptMinTrackSize.y = 650;
        }
        _ => {}
    }
    0
}

#[cfg(test)]
#[path = "skill_native_tests.rs"]
mod tests;
