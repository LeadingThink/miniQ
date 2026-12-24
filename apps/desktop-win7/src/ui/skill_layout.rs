//! Skill library bounds and control identities, testable without Win32.
use super::layout::Bounds;
pub(super) const LIST: usize = 4101;
pub(super) const EDIT: usize = 4102;
pub(super) const INFO: usize = 4103;
pub(super) const STATUS: usize = 4104;
pub(super) const REFRESH: usize = 4105;
pub(super) const IMPORT: usize = 4106;
pub(super) const DISTILL: usize = 4107;
pub(super) const SAVE: usize = 4108;
pub(super) const USE: usize = 4109;
pub(super) const ENABLE: usize = 4110;
pub(super) const IMPORT_FILE: usize = 4111;
pub(super) const DISABLE: usize = 4112;
pub(super) const SPLITTER: usize = 4113;
pub(super) const SEARCH: usize = 4114;
pub(super) const RENAME: usize = 4115;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ControlState {
    pub idle: bool,
    pub editable: bool,
    pub can_distill: bool,
    pub can_use: bool,
    pub can_enable: bool,
    pub can_disable: bool,
    pub can_rename: bool,
}

pub(super) fn controls_changed(previous: Option<ControlState>, current: ControlState) -> bool {
    previous != Some(current)
}

pub(super) fn bounds(width: i32, height: i32, list_width: i32) -> Vec<Bounds> {
    let w = width.max(840);
    let h = height.max(560);
    let list_width = list_width.clamp(180, w - 578);
    let content_x = list_width + 24;
    let content_width = w - content_x - 12;
    [
        (REFRESH, 12, 12, list_width, 32),
        (IMPORT, 12, 52, list_width, 32),
        (IMPORT_FILE, 12, 92, list_width, 32),
        (SEARCH, 12, 132, list_width, 32),
        (LIST, 12, 176, list_width, h - 188),
        (SPLITTER, list_width + 14, 12, 8, h - 24),
        (DISTILL, content_x, 12, 112, 32),
        (SAVE, content_x + 118, 12, 80, 32),
        (USE, content_x + 204, 12, 100, 32),
        (ENABLE, content_x + 310, 12, 76, 32),
        (DISABLE, content_x + 392, 12, 76, 32),
        (RENAME, content_x + 474, 12, 80, 32),
        (INFO, content_x, 56, content_width, 100),
        (EDIT, content_x, 168, content_width, h - 272),
        (STATUS, content_x, h - 92, content_width, 80),
    ]
    .into_iter()
    .map(|(id, x, y, width, height)| Bounds {
        id,
        x,
        y,
        width,
        height,
    })
    .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn skill_library_controls_fit_and_do_not_overlap() {
        for (w, h) in [(840, 560), (984, 721), (1400, 1000)] {
            let items = bounds(w, h, 240);
            for (index, item) in items.iter().enumerate() {
                assert!(item.width > 0 && item.height > 0 && item.x >= 0 && item.y >= 0);
                assert!(item.x + item.width <= w && item.y + item.height <= h);
                for other in &items[index + 1..] {
                    assert!(
                        item.x + item.width <= other.x
                            || other.x + other.width <= item.x
                            || item.y + item.height <= other.y
                            || other.y + other.height <= item.y,
                        "{item:?} overlaps {other:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn skill_library_splitter_clamps_both_panes_and_moves_content() {
        let narrow = bounds(1000, 700, 20);
        let wide = bounds(1000, 700, 900);
        let narrow_list = narrow.iter().find(|item| item.id == LIST).unwrap();
        let wide_list = wide.iter().find(|item| item.id == LIST).unwrap();
        let narrow_edit = narrow.iter().find(|item| item.id == EDIT).unwrap();
        let wide_edit = wide.iter().find(|item| item.id == EDIT).unwrap();

        assert_eq!(narrow_list.width, 180);
        assert_eq!(wide_list.width, 422);
        assert!(wide_edit.x > narrow_edit.x);
        assert!(wide_edit.width < narrow_edit.width);
        assert!(wide_edit.width >= 420);
    }

    #[test]
    fn repeated_poll_with_same_control_state_does_not_request_a_redraw() {
        let idle = ControlState {
            idle: true,
            editable: true,
            can_distill: true,
            can_use: true,
            can_enable: false,
            can_disable: true,
            can_rename: true,
        };
        assert!(controls_changed(None, idle));
        assert!(!controls_changed(Some(idle), idle));

        let busy = ControlState {
            idle: false,
            ..idle
        };
        assert!(controls_changed(Some(idle), busy));
    }
}
