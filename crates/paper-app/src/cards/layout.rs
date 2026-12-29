//! The grid of cards: each row holds as many sheets as fit, centered in
//! equal columns. Even a short last row starts in the first column.

use std::ops::Range;

/// How the cards of the library are laid out in a pane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grid {
    /// Cards in a full row, at least one.
    pub columns: usize,
    /// The width of each card's sheet, in whole pixels.
    pub sheet_width: f32,
    /// Extra space on either side of each sheet once it stops growing.
    pub inset: f32,
}

impl Grid {
    /// The grid for a pane `width` wide, with at least `gap` between cards.
    /// Only a pane narrower than one sheet can shrink a sheet below `min`.
    pub fn new(width: f32, min: f32, max: f32, gap: f32) -> Self {
        let columns = (((width + gap) / (min + gap)).floor() as usize).max(1);
        let gaps = gap * (columns - 1) as f32;
        let column = (width - gaps) / columns as f32;
        let sheet_width = column.floor().clamp(1., max);
        Self {
            columns,
            sheet_width,
            inset: (column - sheet_width).max(0.) / 2.,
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

/// The card an arrow key goes to from `card`, one of `cards` in rows of
/// `columns`. Left and right go on in the next row, and down goes to the
/// last card when the row below is too short.
pub fn step(card: usize, across: isize, down: isize, columns: usize, cards: usize) -> usize {
    let last = cards.saturating_sub(1);
    if down > 0 && card / columns == last / columns {
        return card;
    }
    card.checked_add_signed(across + down * columns as isize)
        .map_or(card, |next| next.min(last))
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
        assert_eq!(grid.inset, 47.5);
    }

    #[test]
    fn capped_sheets_share_the_spare_width_until_another_column_fits() {
        let grid = Grid::new(1140., 150., 156., 48.);
        assert_eq!((grid.columns, grid.sheet_width, grid.inset), (6, 150., 0.));
        let grid = Grid::new(1137., 150., 156., 48.);
        assert_eq!(
            (grid.columns, grid.sheet_width, grid.inset),
            (5, 156., 16.5)
        );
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

    #[test]
    fn an_arrow_key_stays_on_the_cards() {
        // Rows of four: 0 to 3, 4 to 7, and 8 and 9.
        for (card, across, down, next) in [
            (0, 1, 0, 1),
            (3, 1, 0, 4),
            (4, -1, 0, 3),
            (0, -1, 0, 0),
            (9, 1, 0, 9),
            (1, 0, 1, 5),
            (5, 0, -1, 1),
            (2, 0, -1, 2),
            (5, 0, 1, 9),
            (7, 0, 1, 9),
            (8, 0, 1, 8),
        ] {
            assert_eq!(step(card, across, down, 4, 10), next, "{card}");
        }
    }
}
