//! Logical-pixel layout, independent of Win32 so it can be tested on every host.
pub const SESSIONS: usize = 1001;
pub const MESSAGES: usize = 1002;
pub const EDITOR: usize = 1003;
pub const SEND: usize = 1004;
pub const OLDER: usize = 1005;
pub const NEW: usize = 1006;
pub const PREVIEW: usize = 1007;
pub const STATUS: usize = 1008;
pub const REFRESH: usize = 1009;
pub const SETTINGS: usize = 1010;
pub const BRAND: usize = 1011;
pub const SUBTITLE: usize = 1012;
pub const MODEL_STATUS: usize = 1013;
pub const SESSION_TITLE: usize = 1014;
pub const EMPTY_SESSIONS: usize = 1015;
pub const INPUT_HINT: usize = 1016;
pub const INTERACTIONS: usize = 1017;
pub const RENAME: usize = 1018;
pub const DELETE: usize = 1019;
pub const DIRECTORY_LABEL: usize = 1020;
pub const DIRECTORY: usize = 1021;
pub const SKILLS: usize = 1022;
pub const SEARCH: usize = 1023;
pub const MIN_WIDTH: i32 = 840;
pub const MIN_HEIGHT: i32 = 620;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    pub id: usize,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

pub fn scale(value: i32, dpi: i32) -> i32 {
    ((i64::from(value) * i64::from(dpi.max(96)) + 48) / 96) as i32
}

pub fn provider_ready(base_url: &str, model: &str) -> bool {
    !base_url.trim().is_empty() && !model.trim().is_empty()
}

pub fn can_send(busy: bool, loading: bool, ready: bool, disconnected: bool, active: bool) -> bool {
    !busy && !loading && ready && !disconnected && active
}

pub fn bounds(width: i32, height: i32, dpi: i32) -> Vec<Bounds> {
    let dpi = dpi.max(96);
    let w = ((i64::from(width.max(0)) * 96) / i64::from(dpi)) as i32;
    let h = ((i64::from(height.max(0)) * 96) / i64::from(dpi)) as i32;
    let w = w.max(MIN_WIDTH);
    let h = h.max(MIN_HEIGHT);
    let left = 24;
    let chat = 256;
    let right = w - 24;
    [
        (BRAND, left, 18, 98, 36),
        (SUBTITLE, 130, 26, 160, 26),
        (MODEL_STATUS, 310, 28, w - 470, 24),
        (SETTINGS, w - 140, 20, 116, 34),
        (SESSION_TITLE, left, 86, 208, 26),
        (NEW, left, 122, 100, 34),
        (REFRESH, 132, 122, 100, 34),
        (RENAME, left, 164, 100, 34),
        (DELETE, 132, 164, 100, 34),
        (SKILLS, left, 208, 208, 34),
        (SEARCH, left, 252, 208, 34),
        (SESSIONS, left, 296, 208, h - 348),
        (EMPTY_SESSIONS, left + 12, 316, 184, 90),
        (OLDER, chat, 82, 116, 32),
        (PREVIEW, chat + 128, 82, 116, 32),
        (INTERACTIONS, chat + 256, 82, 116, 32),
        (DIRECTORY_LABEL, chat, 130, 76, 24),
        (DIRECTORY, chat + 80, 126, right - chat - 80, 26),
        (MESSAGES, chat, 164, right - chat, h - 386),
        (INPUT_HINT, chat, h - 208, right - chat, 24),
        (EDITOR, chat, h - 176, right - chat - 108, 116),
        (SEND, right - 96, h - 176, 96, 38),
        (STATUS, left, h - 34, right - left, 24),
    ]
    .into_iter()
    .map(|(id, x, y, width, height)| Bounds {
        id,
        x: scale(x, dpi),
        y: scale(y, dpi),
        width: scale(width, dpi),
        height: scale(height, dpi),
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_fit_minimum_and_scaled_clients() {
        for dpi in [96, 120, 144, 192] {
            for (w, h) in [(MIN_WIDTH, MIN_HEIGHT), (1100, 760), (1600, 1000)] {
                let width = scale(w, dpi);
                let height = scale(h, dpi);
                let controls = bounds(width, height, dpi);
                for item in &controls {
                    assert!(item.x >= 0 && item.y >= 0 && item.width > 0 && item.height > 0);
                    assert!(
                        item.x + item.width <= width && item.y + item.height <= height,
                        "{item:?}"
                    );
                }
                let get = |id| controls.iter().find(|item| item.id == id).unwrap();
                assert!(get(SKILLS).y + get(SKILLS).height < get(SEARCH).y);
                assert!(get(SEARCH).y + get(SEARCH).height < get(SESSIONS).y);
                assert!(get(SESSIONS).x + get(SESSIONS).width < get(MESSAGES).x);
                assert!(get(INTERACTIONS).y + get(INTERACTIONS).height < get(DIRECTORY).y);
                assert!(get(DIRECTORY_LABEL).x + get(DIRECTORY_LABEL).width < get(DIRECTORY).x);
                assert!(get(DIRECTORY).y + get(DIRECTORY).height < get(MESSAGES).y);
                assert_eq!(
                    get(DIRECTORY).x + get(DIRECTORY).width,
                    width - scale(24, dpi)
                );
                assert!(get(MESSAGES).y + get(MESSAGES).height < get(INPUT_HINT).y);
                assert!(get(EDITOR).x + get(EDITOR).width < get(SEND).x);
            }
        }
    }

    #[test]
    fn ready_requires_address_and_model_but_not_a_key() {
        assert!(provider_ready("http://localhost:11434/v1", "local-model"));
        assert!(!provider_ready("  ", "model"));
        assert!(!provider_ready("http://localhost", "\t"));
    }

    #[test]
    fn send_has_one_gate_for_every_busy_and_connection_state() {
        assert!(can_send(false, false, true, false, true));
        assert!(!can_send(true, false, true, false, true));
        assert!(!can_send(false, true, true, false, true));
        assert!(!can_send(false, false, false, false, true));
        assert!(!can_send(false, false, true, true, true));
        assert!(!can_send(false, false, true, false, false));
    }
}
