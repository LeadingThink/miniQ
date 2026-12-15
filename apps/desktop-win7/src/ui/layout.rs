//! Logical-pixel layout for the modern two-column Win7 shell, testable on every host.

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
pub const THEME_TOGGLE: usize = 1024;
pub const STOP: usize = 1025;
pub const APPROVAL_MODE: usize = 1026;

pub const SIDEBAR_WIDTH: i32 = 320;
pub const SESSION_ROW_HEIGHT: i32 = 44;
pub const HEADER_HEIGHT: i32 = 56;
pub const MIN_WIDTH: i32 = 880;
pub const MIN_HEIGHT: i32 = 640;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    pub id: usize,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChromeRegions {
    pub sidebar_right: i32,
    pub header_bottom: i32,
    pub directory_pill: Bounds,
    pub composer_card: Bounds,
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

pub fn can_stop(
    sending: bool,
    status: &str,
    cancelling: bool,
    disconnected: bool,
    active: bool,
) -> bool {
    active
        && !disconnected
        && !cancelling
        && (sending || matches!(status, "running" | "waiting_approval"))
}

fn logical_size(width: i32, height: i32, dpi: i32) -> (i32, i32) {
    let dpi = dpi.max(96);
    let w = ((i64::from(width.max(0)) * 96) / i64::from(dpi)) as i32;
    let h = ((i64::from(height.max(0)) * 96) / i64::from(dpi)) as i32;
    (w.max(MIN_WIDTH), h.max(MIN_HEIGHT))
}

pub fn chrome(width: i32, height: i32, dpi: i32) -> ChromeRegions {
    let dpi = dpi.max(96);
    let (w, h) = logical_size(width, height, dpi);
    let stage_left = SIDEBAR_WIDTH + 20;
    let stage_w = w - stage_left - 20;
    let composer_top = h - 166;
    let composer_h = 132;
    ChromeRegions {
        sidebar_right: scale(SIDEBAR_WIDTH, dpi),
        header_bottom: scale(HEADER_HEIGHT, dpi),
        directory_pill: Bounds {
            id: 0,
            x: scale(stage_left, dpi),
            y: scale(64, dpi),
            width: scale(stage_w, dpi),
            height: scale(30, dpi),
        },
        composer_card: Bounds {
            id: 0,
            x: scale(stage_left, dpi),
            y: scale(composer_top, dpi),
            width: scale(stage_w, dpi),
            height: scale(composer_h, dpi),
        },
    }
}

pub fn bounds(width: i32, height: i32, dpi: i32) -> Vec<Bounds> {
    let dpi = dpi.max(96);
    let (w, h) = logical_size(width, height, dpi);

    let sb_pad = 16;
    let sb_inner = SIDEBAR_WIDTH - sb_pad * 2;
    let sidebar_action_w = (sb_inner - 8) / 2;
    let stage_left = SIDEBAR_WIDTH + 20;
    let stage_right = w - 20;
    let stage_w = stage_right - stage_left;

    // Header right toolbar: OLDER(88) + 8 + PREVIEW(86) + 8 + INTERACTIONS(90) + 8 + SETTINGS(96)
    let settings_w = 96;
    let interact_w = 90;
    let preview_w = 86;
    let older_w = 88;
    let tool_gap = 8;
    let settings_x = stage_right - settings_w;
    let interact_x = settings_x - tool_gap - interact_w;
    let preview_x = interact_x - tool_gap - preview_w;
    let older_x = preview_x - tool_gap - older_w;

    let model_x = stage_left;
    let model_w = (older_x - model_x - 12).max(120);

    let composer_top = h - 166;
    let send_w = 92;
    let stop_w = 92;
    let composer_action_gap = 8;
    let send_h = 34;

    [
        // Left sidebar header & primary actions
        (BRAND, sb_pad + 28, 16, 84, 30),
        (SUBTITLE, sb_pad + 124, 22, 56, 20),
        (THEME_TOGGLE, SIDEBAR_WIDTH - sb_pad - 96, 14, 96, 34),
        (NEW, sb_pad, 66, sb_inner, 40),
        (SEARCH, sb_pad, 116, sidebar_action_w, 34),
        (
            SKILLS,
            sb_pad + sidebar_action_w + 8,
            116,
            sidebar_action_w,
            34,
        ),
        (SESSION_TITLE, sb_pad + 2, 166, 96, 22),
        (REFRESH, sb_pad, 194, 84, 32),
        (RENAME, sb_pad + 92, 194, 100, 32),
        (DELETE, sb_pad + 200, 194, 88, 32),
        (SESSIONS, 10, 238, SIDEBAR_WIDTH - 20, h - 254),
        (EMPTY_SESSIONS, sb_pad + 8, 258, sb_inner - 16, 88),
        // Right top header bar
        (MODEL_STATUS, model_x, 16, model_w, 24),
        (OLDER, older_x, 13, older_w, 30),
        (PREVIEW, preview_x, 13, preview_w, 30),
        (INTERACTIONS, interact_x, 13, interact_w, 30),
        (SETTINGS, settings_x, 13, settings_w, 30),
        // Working directory pill row
        (DIRECTORY_LABEL, stage_left + 12, 68, 60, 22),
        (DIRECTORY, stage_left + 74, 68, stage_w - 222, 22),
        (APPROVAL_MODE, stage_right - 132, 64, 120, 30),
        // Rich custom-drawn chat canvas
        (
            MESSAGES,
            SIDEBAR_WIDTH + 1,
            102,
            w - SIDEBAR_WIDTH - 1,
            composer_top - 110,
        ),
        // Floating composer card interior
        (EDITOR, stage_left + 14, composer_top + 12, stage_w - 28, 74),
        (
            INPUT_HINT,
            stage_left + 14,
            composer_top + 96,
            (stage_w - send_w - stop_w - composer_action_gap - 38).max(120),
            24,
        ),
        (
            STOP,
            stage_right - send_w - stop_w - composer_action_gap - 12,
            composer_top + 90,
            stop_w,
            send_h,
        ),
        (
            SEND,
            stage_right - send_w - 12,
            composer_top + 90,
            send_w,
            send_h,
        ),
        // Bottom status strip
        (STATUS, stage_left, h - 26, stage_w, 20),
    ]
    .into_iter()
    .map(|(id, x, y, width, height)| {
        let sx = scale(x, dpi);
        let sy = scale(y, dpi);
        Bounds {
            id,
            x: sx,
            y: sy,
            width: (scale(x + width, dpi) - sx).max(1),
            height: (scale(y + height, dpi) - sy).max(1),
        }
    })
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn controls_fit_minimum_and_scaled_clients() {
        for dpi in [96, 120, 144, 192] {
            for (w, h) in [(MIN_WIDTH, MIN_HEIGHT), (1180, 780), (1600, 1000)] {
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
                assert!(get(NEW).y + get(NEW).height < get(SEARCH).y);
                assert!(get(SEARCH).x + get(SEARCH).width < get(SKILLS).x);
                assert!(get(SKILLS).y + get(SKILLS).height < get(SESSIONS).y);
                assert!(get(SESSIONS).x + get(SESSIONS).width < get(MESSAGES).x);
                assert!(get(MODEL_STATUS).x + get(MODEL_STATUS).width < get(OLDER).x);
                assert!(get(OLDER).x + get(OLDER).width < get(PREVIEW).x);
                assert!(get(PREVIEW).x + get(PREVIEW).width < get(INTERACTIONS).x);
                assert!(get(INTERACTIONS).x + get(INTERACTIONS).width < get(SETTINGS).x);
                assert!(get(DIRECTORY_LABEL).x + get(DIRECTORY_LABEL).width < get(DIRECTORY).x);
                assert!(get(DIRECTORY).x + get(DIRECTORY).width < get(APPROVAL_MODE).x);
                assert!(get(APPROVAL_MODE).y + get(APPROVAL_MODE).height < get(MESSAGES).y);
                assert!(get(DIRECTORY).y + get(DIRECTORY).height < get(MESSAGES).y);
                assert!(get(MESSAGES).y + get(MESSAGES).height < get(EDITOR).y);
                assert!(get(EDITOR).y + get(EDITOR).height < get(SEND).y);
                assert!(get(INPUT_HINT).x + get(INPUT_HINT).width < get(STOP).x);
                assert!(get(STOP).x + get(STOP).width < get(SEND).x);
                assert!(get(SEND).y + get(SEND).height < get(STATUS).y);
            }
        }
    }

    #[test]
    fn stop_is_available_only_for_an_active_turn() {
        assert!(can_stop(true, "idle", false, false, true));
        assert!(can_stop(false, "running", false, false, true));
        assert!(can_stop(false, "waiting_approval", false, false, true));
        for status in ["", "idle", "failed", "cancelling"] {
            assert!(!can_stop(false, status, false, false, true));
        }
        assert!(!can_stop(true, "running", true, false, true));
        assert!(!can_stop(true, "running", false, true, true));
        assert!(!can_stop(true, "running", false, false, false));
    }

    #[test]
    fn sidebar_header_and_actions_have_room_for_chinese_labels_at_every_scale() {
        for dpi in [96, 120, 144, 168, 192] {
            let controls = bounds(scale(MIN_WIDTH, dpi), scale(MIN_HEIGHT, dpi), dpi);
            let get = |id| controls.iter().find(|item| item.id == id).unwrap();
            for (left, right) in [
                (BRAND, SUBTITLE),
                (SUBTITLE, THEME_TOGGLE),
                (REFRESH, RENAME),
                (RENAME, DELETE),
            ] {
                assert!(
                    get(left).x + get(left).width + scale(8, dpi) <= get(right).x,
                    "sidebar controls overlap at {dpi} DPI: {left} / {right}"
                );
            }
            for id in [THEME_TOGGLE, REFRESH, RENAME, DELETE] {
                assert!(
                    get(id).width >= scale(84, dpi),
                    "label is squeezed: {id} at {dpi} DPI"
                );
                assert!(get(id).height >= scale(32, dpi));
            }
            assert!(get(SESSIONS).width >= scale(300, dpi));
            assert!(get(DELETE).y + get(DELETE).height + scale(12, dpi) <= get(SESSIONS).y);
            assert_eq!(get(SEARCH).width, get(SKILLS).width);
            assert_eq!(
                get(NEW).x + get(NEW).width,
                get(SKILLS).x + get(SKILLS).width
            );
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
