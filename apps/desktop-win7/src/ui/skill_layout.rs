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

pub(super) fn bounds(width: i32, height: i32) -> Vec<Bounds> {
    let w = width.max(840);
    let h = height.max(560);
    [
        (REFRESH, 12, 12, 240, 32),
        (IMPORT, 12, 52, 240, 32),
        (IMPORT_FILE, 12, 92, 240, 32),
        (LIST, 12, 136, 240, h - 148),
        (DISTILL, 264, 12, 126, 32),
        (SAVE, 398, 12, 126, 32),
        (USE, 532, 12, 146, 32),
        (ENABLE, 686, 12, 140, 32),
        (INFO, 264, 56, w - 276, 100),
        (EDIT, 264, 168, w - 276, h - 272),
        (STATUS, 264, h - 92, w - 276, 80),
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
            let items = bounds(w, h);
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
}
