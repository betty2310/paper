//! A reader tab: the pages of one PDF in a scrolling column, with a floating
//! capsule for the page number and the zoom.
//!
//! The list lays out every page at its size in points times the zoom, so the
//! scroll bar is right before any page is drawn. A page is drawn only when
//! the list asks for it (on screen or just next to it): PDFium renders it on
//! its worker thread, and the page shows white until the bitmap arrives.
//! Pages that leave the screen give their bitmaps back to the GPU.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::{IconName, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use paper_pdf::{DocumentId, OutlineItem, PageSize, Pdf};

use crate::theme::metrics;

/// At most this many pages render at once. The list asks again after each
/// one arrives, so the pages on screen always come first.
const MAX_RENDERING: usize = 2;
/// Pages this far outside the screen keep their bitmaps.
const KEEP_AROUND: usize = 2;
/// Bitmaps are rendered at a multiple of this many pixels per point, so a
/// small zoom change does not render every page again.
const SCALE_STEP: f32 = 0.25;
/// Past this many pixels per point a page bitmap gets too large (a letter
/// page at 5 is 3060 × 3960 pixels, 48 MB). Higher zooms stretch it.
const MAX_SCALE: f32 = 5.0;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Zoom {
    /// The widest page fills the reader's width.
    FitWidth,
    /// Logical pixels per point.
    Scale(f32),
}

enum State {
    Opening,
    Open {
        document: DocumentId,
        sizes: Vec<PageSize>,
        outline: Vec<OutlineItem>,
    },
    Failed(SharedString),
}

struct PageImage {
    /// Device pixels per point.
    scale: f32,
    image: Arc<RenderImage>,
}

pub struct Reader {
    pdf: Option<Pdf>,
    pub item_id: String,
    pub attachment_id: String,
    pub title: SharedString,
    state: State,
    zoom: Zoom,
    /// The reader's width the fit-width zoom was made for.
    width: f32,
    list: ListState,
    pages: HashMap<usize, PageImage>,
    rendering: HashSet<usize>,
    visible: Range<usize>,
    /// When the first page bitmap arrived, for `--bench`.
    pub first_page_at: Option<std::time::Instant>,
    _open: Task<()>,
}

impl Reader {
    /// Opens `path` on the PDFium worker. `pdf` is `None` when the app found
    /// no PDFium library; the tab then says so.
    pub fn new(
        pdf: Option<Pdf>,
        item_id: String,
        attachment_id: String,
        title: SharedString,
        path: String,
        start: Option<(usize, f32)>,
        cx: &mut Context<Self>,
    ) -> Self {
        let list = ListState::new(0, ListAlignment::Top, px(800.));
        let this = cx.entity().downgrade();
        list.set_scroll_handler(move |event, window, cx| {
            let range = event.visible_range.clone();
            this.update(cx, |reader, cx| reader.release_far_pages(range, window, cx))
                .ok();
        });
        let open = match pdf.clone() {
            Some(pdf) => cx.spawn(async move |this, cx| {
                let opened = cx
                    .background_executor()
                    .spawn(async move {
                        let (document, sizes) = pdf.open(std::path::Path::new(&path))?;
                        let outline = pdf.outline(document).unwrap_or_default();
                        Ok::<_, paper_pdf::PdfError>((document, sizes, outline))
                    })
                    .await;
                this.update(cx, |reader, cx| {
                    reader.state = match opened {
                        Ok((document, sizes, outline)) => {
                            reader.list.reset(sizes.len());
                            if let Some((page, zoom)) = start {
                                if zoom > 0. {
                                    reader.zoom = Zoom::Scale(zoom);
                                }
                                reader.list.scroll_to(ListOffset {
                                    item_ix: page.min(sizes.len().saturating_sub(1)),
                                    offset_in_item: px(0.),
                                });
                            }
                            State::Open {
                                document,
                                sizes,
                                outline,
                            }
                        }
                        Err(error) => State::Failed(format!("Cannot open the PDF: {error}").into()),
                    };
                    cx.notify();
                })
                .ok();
            }),
            None => Task::ready(()),
        };
        Self {
            state: if pdf.is_some() {
                State::Opening
            } else {
                State::Failed("PDFium is missing. Set PAPER_PDFIUM_DIR to its folder.".into())
            },
            pdf,
            item_id,
            attachment_id,
            title,
            zoom: Zoom::FitWidth,
            width: 0.,
            list,
            pages: HashMap::new(),
            rendering: HashSet::new(),
            visible: 0..0,
            first_page_at: None,
            _open: open,
        }
    }

    /// The page at the top of the screen, 0 based.
    pub fn current_page(&self) -> usize {
        self.list.logical_scroll_top().item_ix
    }

    pub fn page_count(&self) -> usize {
        match &self.state {
            State::Open { sizes, .. } => sizes.len(),
            _ => 0,
        }
    }

    /// The zoom to remember for the paper: 0 means fit width.
    pub fn saved_zoom(&self) -> f32 {
        match self.zoom {
            Zoom::FitWidth => 0.,
            Zoom::Scale(scale) => scale,
        }
    }

    pub fn outline(&self) -> &[OutlineItem] {
        match &self.state {
            State::Open { outline, .. } => outline,
            _ => &[],
        }
    }

    #[cfg_attr(not(feature = "bench"), allow(dead_code))]
    pub fn scroll_by(&self, distance: Pixels) {
        self.list.scroll_by(distance);
    }

    pub fn go_to_page(&mut self, page: usize, cx: &mut Context<Self>) {
        self.list.scroll_to(ListOffset {
            item_ix: page.min(self.page_count().saturating_sub(1)),
            offset_in_item: px(0.),
        });
        cx.notify();
    }

    /// Logical pixels per point now.
    fn scale(&self) -> f32 {
        match (self.zoom, &self.state) {
            (Zoom::Scale(scale), _) => scale,
            (Zoom::FitWidth, State::Open { sizes, .. }) => {
                let widest = sizes.iter().map(|size| size.width).fold(1., f32::max);
                ((self.width - 2. * f32::from(metrics::PAGE_MARGIN)) / widest).max(0.1)
            }
            (Zoom::FitWidth, _) => 1.,
        }
    }

    pub fn zoom_percent(&self) -> u32 {
        (self.scale() * 100.).round() as u32
    }

    pub fn zoom_by(&mut self, factor: f32, cx: &mut Context<Self>) {
        let scale = (self.scale() * factor).clamp(metrics::MIN_ZOOM, metrics::MAX_ZOOM);
        self.set_zoom(Zoom::Scale(scale), cx);
    }

    pub fn fit_width(&mut self, cx: &mut Context<Self>) {
        self.set_zoom(Zoom::FitWidth, cx);
    }

    fn set_zoom(&mut self, zoom: Zoom, cx: &mut Context<Self>) {
        if zoom == self.zoom {
            return;
        }
        // Keep the page at the top of the screen in place.
        let top = self.list.logical_scroll_top();
        let before = self.scale();
        self.zoom = zoom;
        let ratio = self.scale() / before;
        self.list.remeasure();
        self.list.scroll_to(ListOffset {
            item_ix: top.item_ix,
            offset_in_item: top.offset_in_item * ratio,
        });
        cx.notify();
    }

    /// Gives back the bitmaps of pages far from the screen.
    fn release_far_pages(&mut self, visible: Range<usize>, window: &mut Window, cx: &mut App) {
        let keep = visible.start.saturating_sub(KEEP_AROUND)..visible.end + KEEP_AROUND;
        self.visible = visible;
        let far: Vec<usize> = self
            .pages
            .keys()
            .copied()
            .filter(|page| !keep.contains(page))
            .collect();
        for page in far {
            if let Some(old) = self.pages.remove(&page) {
                cx.drop_image(old.image, Some(window));
            }
        }
    }

    fn request(&mut self, page: usize, scale: f32, cx: &mut Context<Self>) {
        let (Some(pdf), State::Open { document, .. }) = (self.pdf.clone(), &self.state) else {
            return;
        };
        let document = *document;
        self.rendering.insert(page);
        cx.spawn(async move |this, cx| {
            let image = cx
                .background_executor()
                .spawn(async move { pdf.render(document, page, scale).map(to_image) })
                .await;
            this.update(cx, |reader, cx| {
                reader.rendering.remove(&page);
                match image {
                    Ok(image) => {
                        reader
                            .first_page_at
                            .get_or_insert_with(std::time::Instant::now);
                        if let Some(old) = reader.pages.insert(page, PageImage { scale, image }) {
                            cx.drop_image(old.image, None);
                        }
                    }
                    Err(error) => eprintln!("paper-app: page {page}: {error}"),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn render_page(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let State::Open { sizes, .. } = &self.state else {
            return div().into_any_element();
        };
        let (size, last) = (sizes[index], index + 1 == sizes.len());
        let scale = self.scale();
        let wanted = render_scale(scale * window.scale_factor());
        let current = self.pages.get(&index).map(|page| page.scale);
        if current != Some(wanted)
            && !self.rendering.contains(&index)
            && self.rendering.len() < MAX_RENDERING
        {
            self.request(index, wanted, cx);
        }
        let picture = self.pages.get(&index).map(|page| page.image.clone());
        div()
            .w_full()
            .flex()
            .justify_center()
            .pt(metrics::PAGE_GAP)
            .when(last, |page| page.pb(metrics::PAGE_GAP))
            .child(
                div()
                    .id(("page", index))
                    .role(Role::Image)
                    .aria_label(format!("Page {}", index + 1))
                    .w(px(size.width * scale))
                    .h(px(size.height * scale))
                    .flex_none()
                    .bg(white())
                    .shadow_sm()
                    .when_some(picture, |page, picture| {
                        page.child(img(picture).size_full().object_fit(ObjectFit::Fill))
                    })
                    .test_support(),
            )
            .into_any_element()
    }

    fn capsule(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let total = self.page_count();
        let page = if total == 0 {
            String::new()
        } else {
            format!("{} of {total}", self.current_page() + 1)
        };
        div()
            .h(metrics::CAPSULE_HEIGHT)
            .px(px(6.))
            .flex()
            .items_center()
            .gap(px(2.))
            .rounded_full()
            .bg(theme.popover)
            .border_1()
            .border_color(theme.border)
            .shadow_md()
            .text_size(px(12.))
            .text_color(theme.muted_foreground)
            .child(
                div()
                    .min_w(px(64.))
                    .px(px(6.))
                    .flex()
                    .justify_center()
                    .child(page),
            )
            .child(
                Button::new("zoom-out")
                    .tooltip("Zoom Out")
                    .ghost()
                    .small()
                    .icon(IconName::Minus)
                    .on_click(
                        cx.listener(|this, _, _, cx| this.zoom_by(1. / metrics::ZOOM_STEP, cx)),
                    ),
            )
            .child(
                div()
                    .id("zoom")
                    .role(Role::Button)
                    .aria_label("Fit Width")
                    .min_w(px(48.))
                    .flex()
                    .justify_center()
                    .cursor_pointer()
                    .child(format!("{}%", self.zoom_percent()))
                    .on_click(cx.listener(|this, _, _, cx| this.fit_width(cx)))
                    .test_support(),
            )
            .child(
                Button::new("zoom-in")
                    .tooltip("Zoom In")
                    .ghost()
                    .small()
                    .icon(IconName::Plus)
                    .on_click(cx.listener(|this, _, _, cx| this.zoom_by(metrics::ZOOM_STEP, cx))),
            )
    }
}

impl Render for Reader {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = metrics::center_width(window.viewport_size().width);
        if (width - self.width).abs() >= 0.5 {
            self.width = width;
            if self.zoom == Zoom::FitWidth {
                self.list.remeasure();
            }
        }
        let theme = cx.theme();
        let background = theme.muted;
        let muted = theme.muted_foreground;
        let content = match &self.state {
            State::Opening => div().into_any_element(),
            State::Failed(message) => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(muted)
                .child(message.clone())
                .into_any_element(),
            State::Open { .. } => div()
                .size_full()
                .relative()
                .on_pinch(cx.listener(|this, event: &PinchEvent, _, cx| {
                    this.zoom_by(1. + event.delta, cx);
                }))
                .child(
                    list(
                        self.list.clone(),
                        cx.processor(|this, index, window, cx| this.render_page(index, window, cx)),
                    )
                    .size_full(),
                )
                .child(Scrollbar::vertical(&self.list))
                .child(
                    div()
                        .absolute()
                        .top(metrics::CAPSULE_INSET)
                        .left_0()
                        .right_0()
                        .flex()
                        .justify_center()
                        .child(self.capsule(cx)),
                )
                .into_any_element(),
        };
        div().size_full().bg(background).child(content)
    }
}

/// Rounds a scale up to the next step and caps it.
fn render_scale(device_scale: f32) -> f32 {
    ((device_scale / SCALE_STEP).ceil() * SCALE_STEP).clamp(SCALE_STEP, MAX_SCALE)
}

/// GPUI keeps images as BGRA in an RGBA buffer, which is PDFium's order.
fn to_image(bitmap: paper_pdf::Bitmap) -> Arc<RenderImage> {
    let buffer = image::RgbaImage::from_raw(bitmap.width, bitmap.height, bitmap.bgra)
        .expect("PDFium returns width × height × 4 bytes");
    Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]))
}

#[cfg(test)]
mod tests {
    use super::render_scale;

    #[test]
    fn render_scale_rounds_up_and_caps() {
        assert_eq!(render_scale(2.0), 2.0);
        assert_eq!(render_scale(2.01), 2.25);
        assert_eq!(render_scale(0.01), 0.25);
        assert_eq!(render_scale(9.0), 5.0);
    }
}
