//! Back and forward through the places a reader jumped from, as a browser
//! does: a link, a table of contents row, a page number, or a search.

/// The most places Back remembers.
const LIMIT: usize = 100;

/// A place in the document: a page, and how far below the page's top edge
/// the view starts, in points, so the place survives a zoom change.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub page: usize,
    pub y: f32,
}

#[derive(Debug, Default)]
pub struct History {
    back: Vec<Place>,
    forward: Vec<Place>,
}

impl History {
    /// Remembers `from` before a jump. A new jump forgets the places that
    /// Forward would go to.
    pub fn record(&mut self, from: Place) {
        self.forward.clear();
        if self.back.last() == Some(&from) {
            return;
        }
        if self.back.len() == LIMIT {
            self.back.remove(0);
        }
        self.back.push(from);
    }

    /// The place to go back to from `now`. Forward then returns to `now`.
    pub fn back(&mut self, now: Place) -> Option<Place> {
        let to = self.back.pop()?;
        self.forward.push(now);
        Some(to)
    }

    pub fn forward(&mut self, now: Place) -> Option<Place> {
        let to = self.forward.pop()?;
        self.back.push(now);
        Some(to)
    }

    pub fn can_go_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_go_forward(&self) -> bool {
        !self.forward.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::{History, Place};

    fn place(page: usize, y: f32) -> Place {
        Place { page, y }
    }

    /// The reader jumps from page 2 to an equation on page 7, scrolls on to
    /// page 8, and goes back. Forward must return to page 8, where the user
    /// was, not to the equation the link pointed at.
    #[test]
    fn forward_returns_to_where_back_was_pressed() {
        let mut history = History::default();
        history.record(place(2, 100.));
        assert_eq!(history.back(place(8, 30.)), Some(place(2, 100.)));
        assert_eq!(history.forward(place(2, 100.)), Some(place(8, 30.)));
        assert_eq!(history.back(place(8, 30.)), Some(place(2, 100.)));
        assert_eq!(history.back(place(2, 100.)), None);

        // A new jump drops the forward places.
        history.record(place(2, 100.));
        assert!(!history.can_go_forward());
    }
}
