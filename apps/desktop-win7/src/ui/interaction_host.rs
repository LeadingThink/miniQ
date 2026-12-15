use super::{wide, Window};
use crate::controller::Command;
use windows_sys::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};

impl Window {
    pub(super) fn refresh_approval_mode(&mut self) {
        self.requests.approval_generation += 1;
        self.requests.approval_mode = None;
        if let Some(session_id) = self.model.active_session.clone() {
            self.command(Command::ReadApproval {
                generation: self.requests.approval_generation,
                session_id,
            });
        }
    }

    pub(super) fn can_change_approval(&self) -> bool {
        !self.requests.disconnected
            && !self.requests.approval_update
            && !self.loading
            && !self.sending
            && self.requests.cancel.is_none()
            && matches!(self.interactions.status.as_str(), "idle" | "failed" | "")
            && self.model.active_session.is_some()
    }

    pub(super) fn choose_approval_mode(&mut self, hwnd: HWND) {
        let Some(session_id) = self.model.active_session.clone() else {
            return;
        };
        let current = match self.requests.approval_mode.as_deref() {
            Some("restrictedAuto") => "完全授权（受限）",
            Some("alwaysAsk") => "手动审批",
            Some("auto") => "自动审批",
            Some("fullAccess") => "完全访问",
            _ => "未能确认",
        };
        let message = format!("当前会话：{current}\n\n是：启用完全授权（受限），仅自动允许调整本会话已有终端的尺寸（需后台支持 PTY）。安装、命令执行和高风险操作不会因此放行。\n否：切回手动审批。\n取消：保留设置。\n\n设置仅影响后续请求，不会处理已弹出的审批。");
        let choice = unsafe {
            MessageBoxW(
                hwnd,
                wide(&message).as_ptr(),
                wide("当前会话 · 审批模式").as_ptr(),
                MB_YESNOCANCEL | MB_DEFBUTTON3 | MB_ICONWARNING,
            )
        };
        let enabled = match choice {
            IDYES if current != "未能确认" => true,
            IDNO => false,
            _ => return,
        };
        self.requests.approval_update = true;
        self.command(Command::SetRestrictedApproval {
            session_id,
            enabled,
        });
        self.sync_controls();
    }

    pub(super) fn show_interactions(&mut self, hwnd: HWND) {
        if self.interaction_window.is_none() {
            match super::super::interaction::InteractionWindow::new(hwnd) {
                Ok(window) => self.interaction_window = Some(window),
                Err(error) => {
                    self.status(&error);
                    return;
                }
            }
        }
        if let Some(window) = &mut self.interaction_window {
            window.sync(&self.interactions, !self.requests.disconnected);
            window.show();
        }
    }
    pub(super) fn poll_interactions(&mut self, hwnd: HWND) {
        if !self.interactions.pending.is_empty() && self.interaction_window.is_none() {
            self.show_interactions(hwnd);
        }
        let actions: Vec<_> = self
            .interaction_window
            .as_ref()
            .map(|window| window.actions.try_iter().collect())
            .unwrap_or_default();
        for action in actions {
            if self.requests.disconnected {
                continue;
            }
            let Some(session_id) = self.model.active_session.clone() else {
                continue;
            };
            if let Some(token) = self.interactions.begin(action.generation, &action.key) {
                self.command(Command::Resolve {
                    token,
                    session_id,
                    answer: action.answer,
                });
            }
        }
        if let Some(window) = &mut self.interaction_window {
            window.sync(&self.interactions, !self.requests.disconnected);
        }
    }
}
