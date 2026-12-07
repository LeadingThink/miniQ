use super::super::skills::SkillWindow;
use super::{read_control, wide, Window, EDITOR};
use windows_sys::Win32::{
    Foundation::HWND,
    UI::{
        Controls::{EM_REPLACESEL, EM_SETSEL},
        WindowsAndMessaging::*,
    },
};
impl Window {
    pub(super) fn show_skills(&mut self, hwnd: HWND) {
        if self.skill_window.is_none() {
            match SkillWindow::new(hwnd, self.client.clone(), self.runtime.clone()) {
                Ok(window) => self.skill_window = Some(window),
                Err(error) => {
                    self.status(&error);
                    return;
                }
            }
        }
        if let Some(window) = &mut self.skill_window {
            window.sync(
                self.model.active_session.clone(),
                !self.requests.disconnected,
            );
            window.show();
        }
    }
    pub(super) fn poll_skills(&mut self) {
        if let Some(window) = &mut self.skill_window {
            window.sync(
                self.model.active_session.clone(),
                !self.requests.disconnected,
            );
        }
        let actions: Vec<_> = self
            .skill_window
            .as_ref()
            .map(|window| window.actions.try_iter().collect())
            .unwrap_or_default();
        for action in actions {
            if self.requests.disconnected || !self.sessions.alive(&action.session) {
                continue;
            }
            let prefix = format!("{}\r\n", action.prompt);
            if self.model.active_session.as_deref() == Some(&action.session) {
                unsafe {
                    SendMessageW(self.control(EDITOR), EM_SETSEL, 0, 0);
                    SendMessageW(
                        self.control(EDITOR),
                        EM_REPLACESEL,
                        1,
                        wide(&prefix).as_ptr() as isize,
                    );
                }
                self.sessions
                    .drafts
                    .insert(action.session, read_control(self.control(EDITOR)));
                self.status("技能调用已插入输入框，请补充本次需求后发送");
            } else {
                let draft = self.sessions.drafts.entry(action.session).or_default();
                draft.insert_str(0, &prefix);
                self.status("技能调用已保存在原会话草稿中");
            }
        }
    }
}
