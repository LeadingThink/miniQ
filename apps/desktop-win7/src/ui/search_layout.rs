//! Native search bounds, testable without a Windows runtime.
use super::layout::Bounds;
pub(super) const QUERY: usize = 4201;
pub(super) const FIND: usize = 4202;
pub(super) const RESULTS: usize = 4203;
pub(super) const DETAIL: usize = 4204;
pub(super) const STATUS: usize = 4205;
pub(super) const MORE: usize = 4206;
pub(super) const OPEN: usize = 4207;

pub(super) fn bounds(width: i32, height: i32) -> Vec<Bounds> {
    let w = width.max(780);
    let h = height.max(540);
    [
        (QUERY, 16, 16, w - 164, 32),
        (FIND, w - 132, 16, 116, 32),
        (STATUS, 16, 60, w - 32, 52),
        (RESULTS, 16, 124, 280, h - 188),
        (DETAIL, 308, 124, w - 324, h - 188),
        (MORE, 16, h - 48, 132, 32),
        (OPEN, w - 164, h - 48, 148, 32),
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
    fn search_controls_fit_and_never_overlap() {
        for (w, h) in [(780, 540), (1000, 760), (1600, 1100)] {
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
