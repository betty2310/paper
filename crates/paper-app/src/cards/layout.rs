//! The grid of cards: every card is one sheet of paper wide, each row holds
//! as many as fit, and the sheets share the width that is left, so a full
//! row fills the pane exactly. The cards keep the sort order, left to right
//! and then down.

use std::ops::Range;

/// How the cards of the library are laid out in a pane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grid {
    /// Cards in a full row, at least one.
    pub columns: usize,
    /// The width of each card's sheet, in whole pixels.
    pub sheet_width: f32,
}

impl Grid {
    /// The grid for a pane `width` wide, with `gap` between cards. A sheet
    /// is at least `min` wide, unless the pane is narrower than one sheet,
    /// and at most `max`, so the one card of a narrow pane does not fill it.
    pub fn new(width: f32, min: f32, max: f32, gap: f32) -> Self {
        let columns = (((width + gap) / (min + gap)).floor() as usize).max(1);
        let gaps = gap * (columns - 1) as f32;
        let sheet_width = ((width - gaps) / columns as f32).floor().clamp(1., max);
        Self {
            columns,
            sheet_width,
        }
    }

    /// The rows that `cards` cards take.
    pub fn rows(&self, cards: usize) -> usize {
        cards.div_ceil(self.columns)
    }

    /// The cards of a row, as indexes into the library's papers.
    pub fn row(&self, row: usize, cards: usize) -> Range<usize> {
        let start = (row * self.columns).min(cards);
        start..(start + self.columns).min(cards)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_holds_as_many_sheets_as_fit_and_fills_the_width() {
        // Four sheets of 164 with gaps of 28 are 740 wide, five are 932.
        for (width, columns, sheet) in [
            (739., 3, 227.),
            (740., 4, 164.),
            (931., 4, 211.),
            (932., 5, 164.),
        ] {
            let grid = Grid::new(width, 164., 260., 28.);
            assert_eq!(
                (grid.columns, grid.sheet_width),
                (columns, sheet),
                "{width}"
            );
            let row = sheet * columns as f32 + 28. * (columns - 1) as f32;
            assert!(row <= width && width - row < columns as f32, "{width}");
        }
    }

    #[test]
    fn a_narrow_pane_keeps_one_sheet_that_fits() {
        // Narrower than a sheet: the sheet shrinks to the pane.
        let grid = Grid::new(100., 164., 260., 28.);
        assert_eq!((grid.columns, grid.sheet_width), (1, 100.));
        // Too narrow for two: one sheet, which stops growing at its limit.
        let grid = Grid::new(355., 164., 260., 28.);
        assert_eq!((grid.columns, grid.sheet_width), (1, 260.));
    }

    #[test]
    fn rows_keep_the_order_and_the_last_one_may_be_short() {
        let grid = Grid::new(740., 164., 260., 28.);
        assert_eq!(grid.rows(0), 0);
        assert_eq!(grid.rows(8), 2);
        assert_eq!(grid.rows(9), 3);
        assert_eq!(grid.row(0, 9), 0..4);
        assert_eq!(grid.row(2, 9), 8..9);
        assert_eq!(grid.row(3, 9), 9..9);
    }
}
