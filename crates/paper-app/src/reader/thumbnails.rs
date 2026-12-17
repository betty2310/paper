//! The Pages view of a reader tab's sidebar: a small picture of each page
//! in one column, with the page at the top of the screen marked. A click on
//! a page jumps there, and Back returns.
//!
//! Every row is as tall as the tallest page needs, so GPUI's uniform list
//! knows the column's height before any row is drawn: the scroll bar is
//! right, and the marked page scrolls into view exactly.
//!
//! Only the rows on screen render, on the PDFium worker and only while no
//! page of the reader itself is rendering, so the pages always come first.
//! Rows far from the screen give their bitmaps back, and the whole strip
//! gives them back when it leaves the screen (`release_thumbnails`).

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use paper_pdf::PageSize;

use crate::theme::metrics;

use super::{PageImage, Reader, State, bitmap_size, page_box, to_image};

/// A page fits a box this wide, and at most `MAX_ASPECT` times as tall, in
/// logical pixels.
const PAGE_WIDTH: f32 = 128.;
const MAX_ASPECT: f32 = 1.5;
/// The ring around the page at the top of the screen, as around a selected
/// card in the library: its width, and its corner radius past the gap.
const RING_WIDTH: Pixels = px(2.);
const RING_RADIUS: Pixels = px(5.);
/// The page number under each page.
const LABEL_HEIGHT: Pixels = px(18.);
const LABEL_GAP: Pixels = px(2.);
/// Space above each row and below the last.
const ROW_GAP: Pixels = px(8.);
/// Rows this far outside the screen keep their bitmaps.
const KEEP_AROUND: usize = 3;

#[derive(Default)]
pub(super) struct Thumbnails {
    scroll: UniformListScrollHandle,
    images: HashMap<usize, PageImage>,
    /// The one page rendering now; thumbnails queue one at a time behind
    /// the reader's pages on the PDFium worker.
    rendering: Option<usize>,
    /// Pages PDFium could not render, so they are not asked again.
    failed: HashSet<usize>,
    /// The page the strip last scrolled into view.
    revealed: Option<usize>,
    /// The rows on screen in the last frame, and the window's scale then.
    on_screen: Range<usize>,
    device: f32,
    /// Whether `load_thumbnails` runs after this frame.
    load_pending: bool,
}

impl Thumbnails {
    pub(super) fn release(&mut self, cx: &mut App) {
        for (_, page) in self.images.drain() {
            cx.drop_image(page.image, None);
        }
    }
}

impl Reader {
    /// The strip, to fill the sidebar's body. It scrolls the current page
    /// into view when the reader moves to another page.
    pub fn thumbnail_strip(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let current = self.current_page();
        if self.thumbnails.revealed != Some(current) {
            self.thumbnails.revealed = Some(current);
            self.thumbnails
                .scroll
                .scroll_to_item(current, ScrollStrategy::Nearest);
        }
        div()
            .size_full()
            .relative()
            .child(
                uniform_list(
                    "thumbnails",
                    self.page_count(),
                    cx.processor(|reader, range, window, cx| {
                        reader.render_thumbnails(range, window, cx)
                    }),
                )
                .track_scroll(&self.thumbnails.scroll)
                .size_full()
                .pb(ROW_GAP),
            )
            .child(Scrollbar::vertical(&self.thumbnails.scroll))
            .into_any_element()
    }

    /// Gives back every thumbnail's bitmap, for a strip that left the
    /// screen. It scrolls to the current page when it comes back.
    pub fn release_thumbnails(&mut self, window: &mut Window, cx: &mut App) {
        for (_, old) in self.thumbnails.images.drain() {
            cx.drop_image(old.image, Some(window));
        }
        self.thumbnails.revealed = None;
    }

    fn render_thumbnails(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let State::Open { sizes, .. } = &self.state else {
            return Vec::new();
        };
        // The list also asks for one row to measure it, before the rows on
        // screen, so the last range of a frame is the one on screen.
        let device = window.scale_factor();
        self.thumbnails.on_screen = range.clone();
        self.thumbnails.device = device;
        if !self.thumbnails.load_pending {
            self.thumbnails.load_pending = true;
            cx.defer_in(window, |reader, _, cx| {
                reader.thumbnails.load_pending = false;
                reader.load_thumbnails(cx);
            });
        }
        let boxes: Vec<(f32, f32)> = range
            .clone()
            .map(|page| thumbnail_box(sizes[page], device))
            .collect();
        // The tallest page sets every row's height; a uniform list measures
        // only one row.
        let tallest = sizes
            .iter()
            .map(|size| thumbnail_box(*size, device).1)
            .fold(0., f32::max);

        let current = self.current_page();
        let theme = cx.theme();
        let (accent, on_accent, hover, muted) = (
            theme.primary,
            theme.primary_foreground,
            theme.border,
            theme.muted_foreground,
        );
        let ring = metrics::RING_GAP + RING_WIDTH;
        range
            .zip(boxes)
            .map(|(page, (width, height))| {
                let selected = page == current;
                let picture = self
                    .thumbnails
                    .images
                    .get(&page)
                    .map(|image| image.image.clone());
                div()
                    .id(("thumbnail", page))
                    .role(Role::Link)
                    .aria_label(format!("Page {}", page + 1))
                    .w_full()
                    .pt(ROW_GAP)
                    .flex()
                    .flex_col()
                    .items_center()
                    .group("thumbnail")
                    .cursor_pointer()
                    .on_click(cx.listener(move |reader, _, _, cx| reader.go_to_page(page, cx)))
                    // Every page sits at the bottom of the same slot, so the
                    // page numbers line up when a page is shorter.
                    .child(
                        div().h(px(tallest) + ring * 2.).flex().items_end().child(
                            div()
                                .p(metrics::RING_GAP)
                                .border(RING_WIDTH)
                                .rounded(RING_RADIUS)
                                .border_color(if selected {
                                    accent
                                } else {
                                    transparent_black()
                                })
                                .when(!selected, |frame| {
                                    frame
                                        .group_hover("thumbnail", |frame| frame.border_color(hover))
                                })
                                .child(
                                    div()
                                        .w(px(width))
                                        .h(px(height))
                                        // A page is paper: white in every
                                        // theme, as in the reader.
                                        .bg(white())
                                        .shadow_xs()
                                        .when_some(picture, |page, picture| {
                                            page.child(
                                                img(picture)
                                                    .size_full()
                                                    .object_fit(ObjectFit::Fill),
                                            )
                                        }),
                                ),
                        ),
                    )
                    .child(
                        div()
                            .mt(LABEL_GAP)
                            .h(LABEL_HEIGHT)
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .rounded_full()
                            .text_size(px(11.))
                            .when(selected, |label| {
                                label
                                    .bg(accent)
                                    .text_color(on_accent)
                                    .font_weight(FontWeight::MEDIUM)
                            })
                            .when(!selected, |label| label.text_color(muted))
                            .child(format!("{}", page + 1)),
                    )
                    .test_support()
                    .into_any_element()
            })
            .collect()
    }

    /// Gives back the bitmaps of rows far from the screen, and asks for the
    /// first row on screen without one, once the reader's own pages are
    /// done.
    fn load_thumbnails(&mut self, cx: &mut Context<Self>) {
        let State::Open { sizes, .. } = &self.state else {
            return;
        };
        let (range, device) = (self.thumbnails.on_screen.clone(), self.thumbnails.device);
        let keep = range.start.saturating_sub(KEEP_AROUND)..range.end + KEEP_AROUND;
        let thumbnails = &mut self.thumbnails;
        thumbnails.images.retain(|page, image| {
            let kept = keep.contains(page);
            if !kept {
                cx.drop_image(image.image.clone(), None);
            }
            kept
        });
        if !self.rendering.is_empty() || thumbnails.rendering.is_some() {
            return;
        }
        let missing = range.filter_map(|page| {
            let (width, height) = thumbnail_box(*sizes.get(page)?, device);
            let wanted = bitmap_size(width, height, device);
            let drawn = thumbnails.images.get(&page).map(|image| image.size);
            (drawn != Some(wanted) && !thumbnails.failed.contains(&page)).then_some((page, wanted))
        });
        if let Some((page, size)) = missing.into_iter().next() {
            self.request_thumbnail(page, size, cx);
        }
    }

    fn request_thumbnail(&mut self, page: usize, size: (u32, u32), cx: &mut Context<Self>) {
        let (Some(pdf), State::Open { document, .. }) = (self.pdf.clone(), &self.state) else {
            return;
        };
        let document = *document;
        self.thumbnails.rendering = Some(page);
        cx.spawn(async move |this, cx| {
            let image = cx
                .background_executor()
                .spawn(async move { pdf.render(document, page, size.0, size.1).map(to_image) })
                .await;
            this.update(cx, |reader, cx| {
                reader.thumbnails.rendering = None;
                match image {
                    Ok(image) => {
                        let new = PageImage { size, image };
                        if let Some(old) = reader.thumbnails.images.insert(page, new) {
                            cx.drop_image(old.image, None);
                        }
                    }
                    Err(error) => {
                        eprintln!("paper-app: thumbnail of page {page}: {error}");
                        reader.thumbnails.failed.insert(page);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }
}

/// A page's box in the strip, in logical pixels on whole device pixels.
fn thumbnail_box(size: PageSize, device: f32) -> (f32, f32) {
    let scale = (PAGE_WIDTH / size.width).min(PAGE_WIDTH * MAX_ASPECT / size.height);
    page_box(size, scale, device)
}
