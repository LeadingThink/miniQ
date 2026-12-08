//! Renders conversation state into the custom-drawn ChatView canvas and working-directory bar.

use super::{read_control, wide, Window, DIRECTORY, MESSAGES};
use crate::ui::{chat_view, transcript_model};
use windows_sys::Win32::UI::WindowsAndMessaging::SetWindowTextW;

impl Window {
    pub(super) fn render(&self) {
        self.render_with_scroll(false);
    }

    pub(super) fn render_with_scroll(&self, reset_scroll: bool) {
        self.render_directory();
        let cards = transcript_model::build_cards(
            &self.model.messages,
            &self.streaming,
            &self.interactions.queue,
        );
        let plain = transcript_model::format_plain_transcript(
            &self.model.messages,
            &self.streaming,
            &self.interactions.queue,
        );
        unsafe {
            chat_view::update(self.control(MESSAGES), cards, plain, reset_scroll);
        }
    }

    #[cfg(test)]
    pub(super) fn transcript_text(&self) -> String {
        unsafe { chat_view::plain_text(self.control(MESSAGES)) }
    }

    pub(super) fn render_directory(&self) {
        let text = self.model.directory_text(self.loading);
        // Streaming and status refreshes must preserve path selection/scroll.
        if read_control(self.control(DIRECTORY)) != text {
            unsafe {
                SetWindowTextW(self.control(DIRECTORY), wide(text).as_ptr());
            }
        }
    }
}
