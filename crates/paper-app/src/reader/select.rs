//! The text selection: two carets, which can be on different pages, the
//! drag that moves one of them and scrolls the view at its edges, Select
//! All, and the copy.

use std::ops::{Range, RangeInclusive};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::notification::Notification;
use gpui_kit::*;
use paper_pdf::{Layout, layout};

use super::{Reader, State};

/// The view scrolls while a drag is this near its top or bottom edge.
const EDGE: Pixels = px(28.);
/// How fast it scrolls there, in logical pixels a second: at the start of
/// the edge, and how much faster at the edge itself.
const EDGE_SPEED: (f32, f32) = (60., 900.);
const FRAME: Duration = Duration::from_millis(16);

/// A place between two characters of a page's text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Caret {
    pub page: usize,
    /// In the page's `Layout`. [`Caret::END`] is the end of the page's
    /// text, whatever its length; Select All does not wait for the text.
    pub index: usize,
}

impl Caret {
    pub const END: usize = usize::MAX;
}

/// Selected text between two carets. The anchor stays where the drag began.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Selection {
    pub anchor: Caret,
    pub focus: Caret,
}

impl Selection {
    pub fn on(page: usize, range: Range<usize>) -> Self {
        Selection {
            anchor: Caret {
                page,
                index: range.start,
            },
            focus: Caret {
                page,
                index: range.end,
            },
        }
    }

    pub fn is_empty(&self) -> bool {
        self.anchor == self.focus
    }

    pub fn ends(&self) -> (Caret, Caret) {
        (self.anchor.min(self.focus), self.anchor.max(self.focus))
    }

    pub fn pages(&self) -> RangeInclusive<usize> {
        let (start, end) = self.ends();
        start.page..=end.page
    }
}

/// The selected characters of one page.
pub(super) struct Selected {
    pub page: usize,
    pub layout: Arc<Layout>,
    /// One range, or the cells of a table's column.
    pub ranges: Vec<Range<usize>>,
}

impl Reader {
    /// The selected characters of `page`, when it has any and its text is
    /// read. A selection over several pages has the first from its start
    /// on, the last up to its end, and all of the pages between.
    #[allow(clippy::single_range_in_vec_init)]
    pub(super) fn selected_on(&self, page: usize) -> Option<Selected> {
        let selection = self.selection?;
        let (start, end) = selection.ends();
        if !selection.pages().contains(&page) {
            return None;
        }
        let layout = self.texts.get(&page)?.clone();
        let at = |caret: Caret| match caret.index {
            Caret::END => layout.text_end(),
            index => index.min(layout.len()),
        };
        let ranges = if start.page == end.page {
            layout.select(at(selection.anchor), at(selection.focus))
        } else {
            let from = if page == start.page { at(start) } else { 0 };
            let to = if page == end.page {
                at(end)
            } else {
                layout.text_end()
            };
            if from < to {
                vec![from..to]
            } else {
                Vec::new()
            }
        };
        (!ranges.is_empty()).then_some(Selected {
            page,
            layout,
            ranges,
        })
    }

    /// The selected characters, page by page.
    pub(super) fn selected(&self) -> Vec<Selected> {
        let pages = self.selection.map(|selection| selection.pages());
        pages
            .into_iter()
            .flatten()
            .filter_map(|page| self.selected_on(page))
            .collect()
    }

    /// True when text is selected. A click without a drag selects nothing.
    pub(super) fn has_selection(&self) -> bool {
        self.selection
            .is_some_and(|selection| !selection.is_empty())
    }

    /// The selected text as a person would type it; see `layout::text`.
    /// Whether a hyphen at a line end belongs to its word is decided by the
    /// words of every page read so far.
    pub(super) fn selected_text(&self, selected: &[Selected]) -> String {
        let parts: Vec<(&Layout, &[Range<usize>])> = selected
            .iter()
            .map(|part| (&*part.layout, part.ranges.as_slice()))
            .collect();
        layout::text(&parts, &|word| {
            self.texts.values().map(|layout| layout.count(word)).sum()
        })
    }

    /// Runs `then` once the text of every page of the selection is read:
    /// at once for a drag, whose pages were on screen, and after reading
    /// the rest for Select All.
    pub(super) fn with_selected_text(
        &mut self,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Context<Self>) + 'static,
    ) {
        let missing: Vec<usize> = self
            .selection
            .map(|selection| selection.pages())
            .into_iter()
            .flatten()
            .filter(|page| !self.texts.contains_key(page))
            .collect();
        let (Some(pdf), State::Open { document, .. }) = (self.pdf.clone(), &self.state) else {
            return;
        };
        if missing.is_empty() {
            then(self, cx);
            return;
        }
        let document = *document;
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
                for (page, text, links) in read {
                    reader.cache_text(page, text, links);
                }
                then(reader, cx);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn copy(&mut self, cx: &mut Context<Self>) {
        self.with_selected_text(cx, |reader, cx| {
            let text = reader.selected_text(&reader.selected());
            if !text.is_empty() {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
        });
    }

    /// Copy as LaTeX (⌥⌘C): the selected formula as LaTeX source between
    /// dollar signs, which a notification shows. A selection that the page
    /// cannot give as a formula with confidence, or one over several
    /// pages, is copied as text, as Copy does, and the notification says
    /// so.
    pub fn copy_latex(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        const TITLE: &str = "Copy as LaTeX";
        // The longest formula a notification shows in full.
        const SHOWN: usize = 160;
        let latex = match self.selected().as_slice() {
            [one] if self.selection.is_some_and(|all| all.pages().count() == 1) => {
                one.layout.latex(&one.ranges)
            }
            _ => None,
        };
        let Some(latex) = latex else {
            self.copy(cx);
            window.push_notification(
                Notification::warning(
                    "Paper could not read the selection as a formula, so it copied the text.",
                )
                .title(TITLE),
                cx,
            );
            return;
        };
        let shown = match latex.char_indices().nth(SHOWN) {
            Some((end, _)) => format!("{}\u{2026}", &latex[..end]),
            None => latex.clone(),
        };
        cx.write_to_clipboard(ClipboardItem::new_string(latex));
        window.push_notification(Notification::success(shown).title(TITLE), cx);
    }

    /// Select All (⌘A): the text of every page.
    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        let Some(last) = self.page_count().checked_sub(1) else {
            return;
        };
        self.close_card();
        self.close_text(cx);
        self.active.clear();
        self.selection = Some(Selection {
            anchor: Caret { page: 0, index: 0 },
            focus: Caret {
                page: last,
                index: Caret::END,
            },
        });
        cx.notify();
    }

    /// The caret under a window position on `page`. `from` is the caret a
    /// drag is at, which keeps it in that caret's column.
    pub(super) fn caret_at(
        &self,
        page: usize,
        position: Point<Pixels>,
        from: Option<Caret>,
    ) -> Option<Caret> {
        let (x, y) = self.page_point(page, position)?;
        let from = from
            .filter(|caret| caret.page == page)
            .map(|caret| caret.index);
        let index = self.texts.get(&page)?.caret_at(x, y, from)?;
        Some(Caret { page, index })
    }

    /// The page on screen that a window position is on, or the nearest one
    /// above or below it: a drag goes on in the gap between two pages and
    /// beside them.
    fn page_near(&self, position: Point<Pixels>) -> Option<usize> {
        let bounds = self.page_bounds.borrow();
        self.pages_on_screen()
            .filter_map(|page| Some((page, bounds.get(&page)?)))
            .min_by_key(|(_, bounds)| {
                (bounds.top() - position.y)
                    .max(position.y - bounds.bottom())
                    .max(Pixels::ZERO)
            })
            .map(|(page, _)| page)
    }

    /// Moves the end of the selection to the pointer, on whatever page it
    /// is, and scrolls on while the pointer is at the view's edge.
    pub(super) fn select_to(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        self.drag_at = Some(position);
        self.extend_to(position, cx);
        if self.edge_speed(position) != 0. && self._edge_scroll.is_none() {
            self._edge_scroll = Some(cx.spawn(async move |this, cx| {
                let mut last = Instant::now();
                loop {
                    cx.background_executor().timer(FRAME).await;
                    let elapsed = last.elapsed().min(4 * FRAME).as_secs_f32();
                    last = Instant::now();
                    let scrolling = this.update(cx, |reader, cx| {
                        let speed = reader
                            .drag_at
                            .filter(|_| reader.pressed.is_some())
                            .map_or(0., |position| reader.edge_speed(position));
                        if speed == 0. {
                            return false;
                        }
                        // The pages are where the last frame drew them.
                        if let Some(position) = reader.drag_at {
                            reader.extend_to(position, cx);
                        }
                        reader.list.scroll_by(px(speed * elapsed));
                        cx.notify();
                        true
                    });
                    if !matches!(scrolling, Ok(true)) {
                        break;
                    }
                }
                this.update(cx, |reader, _| reader._edge_scroll = None).ok();
            }));
        }
    }

    fn extend_to(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(selection) = self.selection else {
            return;
        };
        let focus = self
            .page_near(position)
            .and_then(|page| self.caret_at(page, position, Some(selection.focus)));
        if let Some(focus) = focus
            && focus != selection.focus
        {
            self.selection = Some(Selection { focus, ..selection });
            cx.notify();
        }
    }

    /// How fast the view scrolls for a drag at `position`, in logical
    /// pixels a second: down for a pointer at the bottom edge, up (below
    /// zero) at the top edge, and faster the nearer the edge.
    fn edge_speed(&self, position: Point<Pixels>) -> f32 {
        let view = self.view.bounds;
        let speed = |into: Pixels| {
            let depth = (into / EDGE).clamp(0., 2.);
            if depth > 0. {
                EDGE_SPEED.0 + EDGE_SPEED.1 * depth * depth
            } else {
                0.
            }
        };
        speed(position.y - (view.bottom() - EDGE)) - speed(view.top() + EDGE - position.y)
    }
}
