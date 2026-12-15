//! Justified rows: the cards of a row share one height, each card is as wide
//! as its figure's shape at that height, and each full row fills the width
//! exactly. The cards keep the sort order, left to right and then down.

use std::ops::Range;

/// A figure narrower than this (width to height) is drawn at this shape, so a
/// tall diagram never makes a card too narrow for its title.
pub const MIN_SHAPE: f32 = 0.8;
/// A figure wider than this is drawn at this shape, so a wide plot never
/// makes a row too short to see.
pub const MAX_SHAPE: f32 = 2.4;

/// One row of cards.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// The cards of the row, as indexes into the shapes.
    pub cards: Range<usize>,
    /// The height of the figure well of each card in the row.
    pub height: f32,
}

/// Puts cards with these shapes (width to height) into rows that are `width`
/// wide, with `gap` between cards. The app fills a row at `target` height
/// until it is full, then scales the row so that it fills the width. The
/// last row keeps the target height and does not fill the width.
pub fn justify(shapes: &[f32], width: f32, target: f32, gap: f32) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut start = 0;
    let mut sum = 0.0;
    for (index, shape) in shapes.iter().enumerate() {
        sum += clamp_shape(*shape);
        let count = index + 1 - start;
        let gaps = gap * (count - 1) as f32;
        if sum * target + gaps >= width {
            rows.push(Row {
                cards: start..index + 1,
                height: ((width - gaps) / sum).max(1.0),
            });
            start = index + 1;
            sum = 0.0;
        }
    }
    if start < shapes.len() {
        rows.push(Row {
            cards: start..shapes.len(),
            height: target,
        });
    }
    rows
}

pub fn clamp_shape(shape: f32) -> f32 {
    if shape.is_finite() {
        shape.clamp(MIN_SHAPE, MAX_SHAPE)
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn widths(row: &Row, shapes: &[f32]) -> Vec<f32> {
        shapes[row.cards.clone()]
            .iter()
            .map(|shape| clamp_shape(*shape) * row.height)
            .collect()
    }

    #[test]
    fn full_rows_fill_the_width_and_keep_the_order() {
        let shapes = [1.6, 1.0, 2.4, 1.2, 0.8, 1.5, 1.9];
        let rows = justify(&shapes, 600.0, 140.0, 12.0);
        let cards: Vec<usize> = rows.iter().flat_map(|row| row.cards.clone()).collect();
        assert_eq!(cards, (0..shapes.len()).collect::<Vec<_>>());
        for row in &rows[..rows.len() - 1] {
            let total: f32 =
                widths(row, &shapes).iter().sum::<f32>() + 12.0 * (row.cards.len() - 1) as f32;
            assert!((total - 600.0).abs() < 0.01, "{row:?} is {total} wide");
        }
    }

    #[test]
    fn a_row_closes_at_the_first_card_that_reaches_the_width() {
        // At 100 high, 2.0 + 2.0 + 2.0 is 600 wide with gaps of 10: 620 > 500,
        // so the row closes after the third card and shrinks below 100. Two
        // cards (410) do not reach 500.
        let rows = justify(&[2.0, 2.0, 2.0, 1.0], 500.0, 100.0, 10.0);
        assert_eq!(rows[0].cards, 0..3);
        assert!((rows[0].height - 80.0).abs() < 0.01);
        assert_eq!(
            rows[1],
            Row {
                cards: 3..4,
                height: 100.0
            }
        );
    }

    #[test]
    fn the_last_row_keeps_the_target_height() {
        let rows = justify(&[1.0, 1.0], 1000.0, 140.0, 12.0);
        assert_eq!(
            rows,
            vec![Row {
                cards: 0..2,
                height: 140.0
            }]
        );
    }

    #[test]
    fn shapes_outside_the_limits_are_clamped() {
        // A 10:1 plot counts as 2.4, and a 1:5 diagram as 0.8.
        let rows = justify(&[10.0, 0.2], 1000.0, 100.0, 0.0);
        let widths = widths(&rows[0], &[10.0, 0.2]);
        assert!(
            (widths[0] - 240.0).abs() < 0.01 && (widths[1] - 80.0).abs() < 0.01,
            "{widths:?}"
        );
    }

    #[test]
    fn one_card_wider_than_the_pane_gets_its_own_shorter_row() {
        let rows = justify(&[2.4, 1.0], 120.0, 100.0, 12.0);
        assert_eq!(rows[0].cards, 0..1);
        assert!((rows[0].height - 50.0).abs() < 0.01);
    }
}
