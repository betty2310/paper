//! Find in the document: every match of the query on every page, the match
//! the user is on, and moving between matches with Return, ⌘G, and ⇧⌘G.
//!
//! Pages keep their text after they are drawn. A search reads the text of
//! the pages not drawn yet in one background request, then finds in all of
//! them.

use std::ops::Range;
use std::sync::Arc;

use gpui_kit::*;
use paper_pdf::text;

use super::history::Place;
use super::{Reader, State};
use crate::theme::metrics;

/// One match: characters of one page.
#[derive(Debug, Clone)]
pub struct Match {
    pub page: usize,
    pub range: Range<usize>,
}

#[derive(Default)]
pub struct Search {
    pub query: String,
    pub matches: Vec<Match>,
    /// The match the user is on.
    pub current: Option<usize>,
    /// True while the text of pages not drawn yet is read.
    pub reading: bool,
    /// True once the place the search started from is in the history, so
    /// Back returns there, not to each match on the way.
    recorded: bool,
}

impl Reader {
    /// The query changed: find it everywhere, and show the first match from
    /// the page on screen on.
    pub(super) fn set_query(&mut self, query: String, cx: &mut Context<Self>) {
        if query == self.search.query {
            return;
        }
        self.search.query = query;
        self.search.current = None;
        if self.search.query.trim().is_empty() {
            self.search.matches.clear();
            cx.notify();
            return;
        }
        if self.read_all_text(cx) {
            self.find_all(cx);
        }
    }

    /// Reads the text and links of every page that has none yet. True when
    /// every page has its text already.
    fn read_all_text(&mut self, cx: &mut Context<Self>) -> bool {
        let (
            Some(pdf),
            State::Open {
                document, sizes, ..
            },
        ) = (self.pdf.clone(), &self.state)
        else {
            return false;
        };
        let missing: Vec<usize> = (0..sizes.len())
            .filter(|page| !self.texts.contains_key(page))
            .collect();
        if missing.is_empty() {
            return true;
        }
        if self.search.reading {
            return false;
        }
        let document = *document;
        self.search.reading = true;
        self.reading_text.extend(missing.iter().copied());
        cx.spawn(async move |this, cx| {
            let read = cx
                .background_executor()
                .spawn(async move {
                    missing
                        .into_iter()
                        .map(|page| (page, pdf.text(document, page), pdf.links(document, page)))
                        .collect::<Vec<_>>()
                })
                .await;
            this.update(cx, |reader, cx| {
                for (page, chars, links) in read {
                    reader.reading_text.remove(&page);
                    match chars {
                        Ok(chars) => {
                            reader.texts.insert(page, Arc::new(chars));
                        }
                        Err(error) => eprintln!("paper-app: text of page {page}: {error}"),
                    }
                    if let Ok(links) = links {
                        reader.links.insert(page, Arc::new(links));
                    }
                }
                reader.search.reading = false;
                if !reader.search.query.trim().is_empty() {
                    reader.find_all(cx);
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
        false
    }

    fn find_all(&mut self, cx: &mut Context<Self>) {
        let query = self.search.query.clone();
        self.search.matches = (0..self.page_count())
            .filter_map(|page| Some((page, self.texts.get(&page)?)))
            .flat_map(|(page, chars)| {
                text::find(chars, &query)
                    .into_iter()
                    .map(move |range| Match { page, range })
            })
            .collect();
        // The first match from the top of the screen on, as browsers do.
        let here = self.place();
        let first = self
            .search
            .matches
            .iter()
            .position(|found| {
                self.match_place(found)
                    .is_some_and(|place| (place.page, place.y) >= (here.page, here.y))
            })
            .or((!self.search.matches.is_empty()).then_some(0));
        self.search.current = first;
        if first.is_some() {
            self.reveal_match(cx);
        }
        cx.notify();
    }

    /// The next match (Return, ⌘G), or the previous one (⇧Return, ⇧⌘G),
    /// round from the end to the start.
    pub fn find_next(&mut self, forward: bool, cx: &mut Context<Self>) {
        let count = self.search.matches.len();
        if count == 0 {
            return;
        }
        self.search.current = Some(match (self.search.current, forward) {
            (None, true) => 0,
            (None, false) => count - 1,
            (Some(at), true) => (at + 1) % count,
            (Some(at), false) => (at + count - 1) % count,
        });
        self.reveal_match(cx);
        cx.notify();
    }

    /// Ends the search: no query, no marks, and Back starts afresh.
    pub(super) fn clear_search(&mut self, cx: &mut Context<Self>) {
        self.search = Search::default();
        cx.notify();
    }

    /// Scrolls the current match into view when it is not, with room above
    /// it. The first such scroll of a search goes into the history.
    fn reveal_match(&mut self, cx: &mut Context<Self>) {
        let Some(found) = self
            .search
            .current
            .and_then(|at| self.search.matches.get(at))
        else {
            return;
        };
        let Some(top) = self.match_place(found) else {
            return;
        };
        let height = self
            .texts
            .get(&found.page)
            .and_then(|chars| {
                text::line_rects(chars, found.range.clone())
                    .iter()
                    .map(|line| line.top - line.bottom)
                    .reduce(f32::max)
            })
            .unwrap_or(0.);
        let view = self.list.viewport_bounds().size.height;
        let (from, to) = (self.offset(self.place()), self.offset(top));
        let bottom = to + height * self.scale();
        if to >= from && bottom <= from + f32::from(view) {
            return;
        }
        // A third of the way down, so the lines before it show too.
        let room = f32::from(view) / 3. / self.scale();
        let place = Place {
            page: top.page,
            y: top.y - room,
        };
        if self.search.recorded {
            self.scroll_to(place);
        } else {
            self.search.recorded = true;
            self.jump_to(place, cx);
        }
    }

    /// The top of a match's first line.
    fn match_place(&self, found: &Match) -> Option<Place> {
        let State::Open { sizes, .. } = &self.state else {
            return None;
        };
        let chars = self.texts.get(&found.page)?;
        let top = text::line_rects(chars, found.range.clone()).first()?.top;
        Some(Place {
            page: found.page,
            y: sizes.get(found.page)?.height - top,
        })
    }

    /// How far `place` is from the top of the first page's gap, in logical
    /// pixels at the zoom now.
    fn offset(&self, place: Place) -> f32 {
        let State::Open { sizes, .. } = &self.state else {
            return 0.;
        };
        let gap = f32::from(metrics::PAGE_GAP);
        let above: f32 = sizes[..place.page.min(sizes.len())]
            .iter()
            .map(|size| gap + size.height * self.scale())
            .sum();
        above + gap + place.y * self.scale()
    }
}
