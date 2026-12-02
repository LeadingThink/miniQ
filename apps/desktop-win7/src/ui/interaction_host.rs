use super::Window;
use crate::controller::Command;
use windows_sys::Win32::Foundation::HWND;

impl Window {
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
