//! Isolated Windows 7 desktop host contracts.

pub mod attachments;
pub mod chat;
pub mod connection;
pub mod controller;
pub mod daemon;
pub mod input;
#[cfg(windows)]
pub mod install;
pub mod interaction;
mod interaction_rpc;
pub mod model_settings;
pub mod platform;
pub mod preview;
pub mod rpc;
pub mod search;
pub mod sessions;
pub mod skills;
pub mod tray;
pub mod ui;
pub mod update;

pub const PRODUCT_ID: &str = "com.leadingthink.miniq.win7";
pub const PRODUCT_NAME: &str = "miniQ Legacy";
pub const DATA_DIRECTORY_NAME: &str = "miniq-win7";

pub fn data_directory() -> std::path::PathBuf {
    std::env::var_os("MINIQ_WIN7_DATA_DIR")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("LOCALAPPDATA")
                .map(|base| std::path::PathBuf::from(base).join(DATA_DIRECTORY_NAME))
        })
        .unwrap_or_else(|| std::path::PathBuf::from(DATA_DIRECTORY_NAME))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_identity_is_isolated_from_modern_desktop() {
        assert_ne!(PRODUCT_ID, "com.leadingthink.miniq");
        assert_eq!(PRODUCT_NAME, "miniQ Legacy");
        assert_eq!(DATA_DIRECTORY_NAME, "miniq-win7");
    }
}
