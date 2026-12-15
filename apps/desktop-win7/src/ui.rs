#[cfg(windows)]
mod attachments;
#[cfg(windows)]
mod chat_paint;
#[cfg(windows)]
mod chat_text;
#[cfg(windows)]
mod chat_view;
#[cfg(windows)]
pub(crate) mod dialog_style;
#[cfg(windows)]
pub(crate) mod icons;
#[cfg(windows)]
mod interaction;
pub mod layout;
pub mod markdown;
#[cfg(windows)]
mod native;
#[cfg(windows)]
pub(crate) mod paint;
#[cfg(windows)]
mod search;
#[cfg(any(windows, test))]
mod search_layout;
#[cfg(windows)]
pub mod settings;
#[cfg(any(windows, test))]
mod skill_layout;
#[cfg(windows)]
mod skills;
pub(crate) mod text_edit;
pub mod theme;
pub mod transcript_model;
#[cfg(windows)]
pub(crate) mod widgets;
#[cfg(windows)]
pub use native::run_native_chat_window;
