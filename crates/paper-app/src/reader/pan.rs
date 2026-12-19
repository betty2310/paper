//! How the view moves over the pages: the axis a scroll gesture keeps, and
//! where the view goes when the zoom changes, so the spot the user zooms on
//! stays where it was.
//!
//! The scrolling content is the column of pages: each page's row is the gap
//! above it and the page, and the last row also has the gap under it. Above
//! the first page the gap is taller, so the reader's controls do not cover
//! it.
//! `tops` holds where each row starts and, at the end, the content's
//! height (see `Reader::page_tops`).

use std::time::{Duration, Instant};

use gpui_kit::{ListOffset, Pixels, Point, TouchPhase, px};

/// A gesture scrolls sideways only when it moves this many times more
/// sideways than up or down. Reading goes down the page, so a slanted
/// swipe scrolls down.
const SIDEWAYS_BIAS: f32 = 1.5;
/// A gesture picks its axis after it moved this far, in logical pixels.
const DECIDE_AFTER: f32 = 4.;
/// Scroll events further apart than this begin a new gesture. Mouse wheels
/// and the momentum after a swipe report no phase.
const GESTURE_GAP: Duration = Duration::from_millis(200);

/// What one scroll event does after the gesture's axis is locked.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    /// The gesture has not moved far enough to pick an axis: nothing moves.
    Undecided,
    /// Up or down: the page list scrolls by the event's vertical delta.
    Vertical,
    /// Sideways, by this much (positive moves the content right).
    Horizontal(Pixels),
}

/// Locks each scroll gesture to the axis it begins on, as Preview and
/// PDF Expert do, so a swipe down never drifts sideways and a swipe
/// sideways never drifts down. The lock lasts through the momentum after
/// the fingers lift.
#[derive(Debug, Default)]
pub struct AxisLock {
    axis: Option<Step>,
    /// The movement before the axis is picked.
    moved: Point<Pixels>,
    last: Option<Instant>,
}

impl AxisLock {
    pub fn step(&mut self, delta: Point<Pixels>, phase: TouchPhase, now: Instant) -> Step {
        let quiet = self
            .last
            .is_none_or(|last| now.duration_since(last) > GESTURE_GAP);
        if matches!(phase, TouchPhase::Started | TouchPhase::Cancelled) || quiet {
            *self = Self::default();
        }
        self.last = Some(now);
        match self.axis {
            Some(Step::Horizontal(_)) => return Step::Horizontal(delta.x),
            Some(step) => return step,
            None => {}
        }
        self.moved += delta;
        let (x, y) = (f32::from(self.moved.x).abs(), f32::from(self.moved.y).abs());
        if x.max(y) < DECIDE_AFTER {
            return Step::Undecided;
        }
        if x > y * SIDEWAYS_BIAS {
            self.axis = Some(Step::Horizontal(px(0.)));
            Step::Horizontal(self.moved.x)
        } else {
            self.axis = Some(Step::Vertical);
            Step::Vertical
        }
    }
}

/// The page whose row holds content height `y`.
pub fn page_at(tops: &[Pixels], y: Pixels) -> usize {
    let pages = tops.len().saturating_sub(1).max(1);
    tops.partition_point(|top| *top <= y)
        .saturating_sub(1)
        .min(pages - 1)
}

/// The list position at content height `y`.
pub fn list_offset(tops: &[Pixels], y: Pixels) -> ListOffset {
    let page = page_at(tops, y);
    ListOffset {
        item_ix: page,
        offset_in_item: y - tops.get(page).copied().unwrap_or_default(),
    }
}

/// The content height of a list position.
pub fn content_y(tops: &[Pixels], offset: ListOffset) -> Pixels {
    tops.get(offset.item_ix).copied().unwrap_or_default() + offset.offset_in_item
}

/// Where content height `y` goes when the rows change from `before` to
/// `after`: a point on a page keeps its place on the page, and the gaps
/// between pages keep their size. `first` is the room above the first page,
/// and `gap` the gap above each other page and under the last.
pub fn rezoom_y(
    before: &[Pixels],
    after: &[Pixels],
    first: Pixels,
    gap: Pixels,
    y: Pixels,
) -> Pixels {
    if before.len() < 2 || before.len() != after.len() {
        return y;
    }
    let page = page_at(before, y);
    let (old_top, old_height) = page_span(before, first, gap, page);
    let (new_top, new_height) = page_span(after, first, gap, page);
    let into = y - old_top;
    if into <= px(0.) {
        new_top + into
    } else if into >= old_height {
        new_top + new_height + (into - old_height)
    } else {
        new_top + into * (new_height / old_height)
    }
}

/// The top of a page and its height, from the rows.
fn page_span(tops: &[Pixels], first: Pixels, gap: Pixels, page: usize) -> (Pixels, Pixels) {
    let last = page + 2 == tops.len();
    let below = if last { gap } else { px(0.) };
    let top = tops[page] + if page == 0 { first } else { gap };
    (top, (tops[page + 1] - below - top).max(px(1.)))
}

/// The left edge of a page `width` wide in content `content` wide: in the
/// middle, on a whole device pixel so the bitmap is not resampled, and at
/// least `margin` from the content's edge.
pub fn page_left(content: f32, width: f32, margin: f32, device: f32) -> f32 {
    ((content - width) / 2. * device)
        .floor()
        .max(margin * device)
        / device
}

/// Where content x goes when a page moves from `before` to `after`, each
/// its left edge and width: a point keeps its place across the page.
pub fn rezoom_x(x: f32, before: (f32, f32), after: (f32, f32)) -> f32 {
    after.0 + (x - before.0) * after.1 / before.1.max(1.)
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use gpui_kit::{ListOffset, TouchPhase, point, px};

    use super::*;

    fn steps(deltas: &[(f32, f32, TouchPhase, u64)]) -> Vec<Step> {
        let start = Instant::now();
        let mut lock = AxisLock::default();
        deltas
            .iter()
            .map(|&(x, y, phase, ms)| {
                lock.step(
                    point(px(x), px(y)),
                    phase,
                    start + Duration::from_millis(ms),
                )
            })
            .collect()
    }

    /// A swipe down that drifts sideways, as a finger does, stays down,
    /// through its momentum after the fingers lift.
    #[test]
    fn a_swipe_down_never_drifts_sideways() {
        use TouchPhase::*;
        let got = steps(&[
            (0., 0., Started, 0),
            (1., -2., Moved, 8),
            (3., -9., Moved, 16),
            (14., -6., Moved, 24),
            (0., 0., Ended, 32),
            (9., -3., Moved, 40),
        ]);
        assert_eq!(
            got,
            [
                Step::Undecided,
                Step::Undecided,
                Step::Vertical,
                Step::Vertical,
                Step::Vertical,
                Step::Vertical
            ]
        );
    }

    /// Only a clearly sideways swipe scrolls sideways, and it does not
    /// drift down; the next gesture picks its own axis.
    #[test]
    fn only_a_clearly_sideways_swipe_scrolls_sideways() {
        use TouchPhase::*;
        // 6 by 5 is slanted, not sideways.
        assert_eq!(steps(&[(6., 5., Moved, 0)]), [Step::Vertical]);
        let got = steps(&[
            (0., 0., Started, 0),
            (3., 1., Moved, 8),
            (5., 1., Moved, 16),
            (6., 9., Moved, 24),
            (0., 0., Started, 400),
            (0., -12., Moved, 408),
        ]);
        assert_eq!(
            got,
            [
                Step::Undecided,
                Step::Undecided,
                Step::Horizontal(px(8.)),
                Step::Horizontal(px(6.)),
                Step::Undecided,
                Step::Vertical
            ]
        );
    }

    /// A mouse wheel has no phase: a pause between notches ends a gesture.
    #[test]
    fn a_pause_ends_a_wheel_gesture() {
        use TouchPhase::Moved;
        let got = steps(&[
            (-20., 0., Moved, 0),
            (0., -20., Moved, 50),
            (0., -20., Moved, 300),
        ]);
        assert_eq!(
            got,
            [
                Step::Horizontal(px(-20.)),
                Step::Horizontal(px(0.)),
                Step::Vertical
            ]
        );
    }

    /// Rows of a 100 px page and a 200 px page, with 30 px of room above
    /// the first and 10 px gaps after it, doubled.
    #[test]
    fn a_point_keeps_its_place_on_its_page_across_a_zoom() {
        let (first, gap) = (px(30.), px(10.));
        let before = [px(0.), px(130.), px(350.)];
        let after = [px(0.), px(230.), px(650.)];
        let rezoom = |y: f32| rezoom_y(&before, &after, first, gap, px(y));
        // 30 px into the second page, 15 % of it, stays at 15 %.
        assert_eq!(rezoom(170.), px(300.));
        // In the gap above it, the gap keeps its size.
        assert_eq!(rezoom(135.), px(235.));
        // In the gap under the last page.
        assert_eq!(rezoom(345.), px(645.));
        // The middle of the first page.
        assert_eq!(rezoom(80.), px(130.));
        // In the room above the first page, the room keeps its size.
        assert_eq!(rezoom(20.), px(20.));
    }

    #[test]
    fn list_offsets_map_onto_content_heights() {
        let tops = [px(0.), px(110.), px(330.)];
        for (y, page) in [(0., 0), (109., 0), (110., 1), (329., 1), (400., 1)] {
            let offset = list_offset(&tops, px(y));
            assert_eq!(offset.item_ix, page, "at {y}");
            assert_eq!(content_y(&tops, offset), px(y));
        }
        let top = ListOffset {
            item_ix: 1,
            offset_in_item: px(5.),
        };
        assert_eq!(content_y(&tops, top), px(115.));
    }

    #[test]
    fn pages_center_on_whole_device_pixels_inside_the_margins() {
        // (1000 - 600.5) / 2 = 199.75, floored to the half pixel at 2×.
        assert_eq!(page_left(1000., 600.5, 24., 2.), 199.5);
        // Wider than the content: at the margin.
        assert_eq!(page_left(1000., 1200., 24., 2.), 24.);
        // A point a quarter across a page stays a quarter across.
        assert_eq!(rezoom_x(150., (100., 200.), (24., 400.)), 124.);
    }
}
