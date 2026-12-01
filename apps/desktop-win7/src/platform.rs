use serde::Serialize;

/// Conservative capability contract, not evidence of Win7 runtime validation.
/// Native file previews do not provide an embedded browser or RPC automation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformCapabilities {
    pub browser_engine: BrowserEngine,
    pub screen_capture: bool,
    pub pointer_input: bool,
    pub keyboard_input: bool,
    pub toast_notifications: bool,
    pub auto_update: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BrowserEngine {
    Unavailable,
}

impl PlatformCapabilities {
    /// No embedded browser or RPC-connected capture/input is currently provided.
    pub const fn unprovisioned() -> Self {
        Self {
            browser_engine: BrowserEngine::Unavailable,
            screen_capture: false,
            pointer_input: false,
            keyboard_input: false,
            toast_notifications: false,
            auto_update: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unprovisioned_host_does_not_claim_unsupported_automation() {
        let capabilities = PlatformCapabilities::unprovisioned();
        assert_eq!(capabilities.browser_engine, BrowserEngine::Unavailable);
        assert!(!capabilities.screen_capture);
        assert!(!capabilities.pointer_input);
        assert!(!capabilities.keyboard_input);
        assert!(!capabilities.toast_notifications);
        assert!(!capabilities.auto_update);
    }

    #[test]
    fn serialized_capabilities_do_not_advertise_a_browser_or_automation() {
        assert_eq!(
            serde_json::to_value(PlatformCapabilities::unprovisioned()).unwrap(),
            serde_json::json!({
                "browserEngine": "unavailable",
                "screenCapture": false,
                "pointerInput": false,
                "keyboardInput": false,
                "toastNotifications": false,
                "autoUpdate": false
            })
        );
    }
}
