use super::{Window, SEARCH};
use crate::ui::search::SearchWindow;
use windows_sys::Win32::{Foundation::HWND, UI::WindowsAndMessaging::SetForegroundWindow};

impl Window {
    pub(super) fn show_search(&mut self, hwnd: HWND) {
        if self.search_window.is_none() {
            match SearchWindow::new(hwnd, self.client.clone(), self.runtime.clone()) {
                Ok(window) => self.search_window = Some(window),
                Err(error) => {
                    self.status(&error);
                    return;
                }
            }
        }
        if let Some(window) = &mut self.search_window {
            window.sync(!self.requests.disconnected, self.requests.can_navigate());
            window.show();
        }
    }
    pub(super) fn poll_search(&mut self, hwnd: HWND) {
        if let Some(window) = &mut self.search_window {
            window.sync(!self.requests.disconnected, self.requests.can_navigate());
        }
        let actions: Vec<_> = self
            .search_window
            .as_ref()
            .map(|window| window.actions.try_iter().collect())
            .unwrap_or_default();
        for session in actions {
            if self.requests.can_navigate() && self.sessions.alive(&session) {
                self.open(session);
                if let Some(window) = &self.search_window {
                    window.hide();
                }
                unsafe {
                    SetForegroundWindow(hwnd);
                }
            } else {
                self.status("会话已删除或暂时无法切换，请刷新搜索结果后重试");
            }
        }
        unsafe {
            windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow(
                self.control(SEARCH),
                (!self.requests.disconnected) as i32,
            );
        }
    }
}
