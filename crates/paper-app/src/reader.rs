//! A reader tab: the pages of one PDF in a scrolling column, under a
//! floating capsule of controls (back and forward, the page number, the
//! zoom, and Find).
//!
//! The list lays out every page at its size in points times the zoom, so the
//! scroll bar is right before any page is drawn. A page is drawn only when
//! the list asks for it (on screen or just next to it): PDFium renders it on
//! its worker thread, and the page shows white until the bitmap arrives.
//! Pages that leave the screen give their bitmaps back to the GPU.
//!
//! The user selects text on one page with the mouse and highlights it from
//! the floating bar or with ⇧⌘H. The highlights paint between the white
//! page and its bitmap, which is transparent where the page has no ink, so
//! the text stays black on top of them. The selection paints over the
//! bitmap in a translucent tint, so a PDF that fills its page or a block
//! (as Typst's `page(fill: ..)` does) cannot hide it.
//!
//! DOIs and arXiv IDs printed on a page get a thin underline. Resting the
//! pointer on one, on an in-text citation, or on an entry of the reference
//! list shows a card with the work (see `works.rs`); a click on a printed
//! identifier pins the card.
//!
//! Every link in the PDF shows as a tinted box, also under the ink. A click
//! on an internal link (a section, an equation, a table, a figure, or a
//! citation) jumps to its destination and marks the line it lands on; a
//! click on a web link opens it. Jumps of every kind feed Back and Forward.
//!
//! A box dragged around a figure stays over the pages in a small panel (see
//! `pins.rs`), and the user can write on a page (see `text_boxes.rs`).

mod history;
mod live;
mod pan;
mod pins;
mod search;
mod select;
mod slide;
mod text_boxes;
mod thumbnails;
mod toolbar;

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::ops::{Range, RangeInclusive};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::ButtonVariant;
use gpui_kit::component::input;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarHandle};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use paper_engine::{
    Annotation, AnnotationKind, AnnotationPatch, Engine, Identifier, NewAnnotation, PageRect,
    ReferenceSource, References,
};
use paper_pdf::{
    Area, DocumentId, Layout, Link, LinkTarget, OutlineItem, PageSize, Pdf, Rect, Renderer,
    TextChar, text,
};

use self::history::{History, Place};
use self::live::OpenDocument;
pub use self::live::{Revision, Source};
use self::pan::{AxisLock, Step};
use self::pins::{Gesture, Pin};
use self::search::Search;
use self::select::{Selected, Selection};
use self::text_boxes::TextEdit;
use self::thumbnails::Thumbnails;
use self::toolbar::Fields;
use crate::markup::{self, BarTarget, LastColor};
use crate::theme::metrics;
use crate::works::{self, Card, CardAction, CardHandler};
use crate::{CopyAsLatex, CopySelection, Find, HighlightSelection};

actions!(
    reader,
    [
        GoBack,
        GoForward,
        GoToPage,
        FindNext,
        FindPrevious,
        /// The next drag on a page draws a box that stays over the pages.
        PinBox,
        /// The next click on a page places a text box.
        AddTextBox,
        /// Opens the selected text box to type in.
        EditTextBox,
        /// Removes the clicked highlight or text box, or the highlights the
        /// selection touches.
        RemoveHighlight,
        /// Escape: ends Pin a Box, Add Text Box, typing in a text box, or the
        /// page number edit, clears the search, or clears the selection.
        Dismiss,
        /// Selects the text of every page.
        SelectAll
    ]
);

/// The key context of a reader tab, for Escape, Remove Highlight, Edit
/// Text Box, and Select All.
pub const KEY_CONTEXT: &str = "Reader";

/// The reader's shortcuts. The workspace sends those without a context to
/// the reader in front, so they work wherever the focus is.
pub fn key_bindings() -> Vec<KeyBinding> {
    // Safari's and Preview's keys on macOS; browsers' elsewhere.
    let mac = cfg!(target_os = "macos");
    let pick = |mac_key: &'static str, other: &'static str| if mac { mac_key } else { other };
    vec![
        KeyBinding::new(pick("cmd-[", "alt-left"), GoBack, None),
        KeyBinding::new(pick("cmd-]", "alt-right"), GoForward, None),
        KeyBinding::new(pick("cmd-alt-g", "ctrl-alt-g"), GoToPage, None),
        KeyBinding::new(pick("cmd-g", "ctrl-g"), FindNext, None),
        KeyBinding::new(pick("cmd-shift-g", "ctrl-shift-g"), FindPrevious, None),
        KeyBinding::new(pick("cmd-shift-b", "ctrl-shift-b"), PinBox, None),
        KeyBinding::new(pick("ctrl-cmd-t", "ctrl-shift-t"), AddTextBox, None),
        KeyBinding::new("escape", Dismiss, Some(KEY_CONTEXT)),
        KeyBinding::new("enter", EditTextBox, Some(KEY_CONTEXT)),
        // Delete Paper's key, which must not reach it with a highlight picked.
        KeyBinding::new(
            pick("cmd-backspace", "delete"),
            RemoveHighlight,
            Some(KEY_CONTEXT),
        ),
        KeyBinding::new("backspace", RemoveHighlight, Some(KEY_CONTEXT)),
        KeyBinding::new(pick("cmd-a", "ctrl-a"), SelectAll, Some(KEY_CONTEXT)),
    ]
}

/// Characters of page text kept before and after a highlight, so the
/// library can find it again if the PDF is ever replaced.
const CONTEXT: usize = 32;

/// At most this many pages render at once. The list asks again after each
/// one arrives, so the pages on screen always come first.
const MAX_RENDERING: usize = 2;
/// Pages this far outside the screen keep their bitmaps.
const KEEP_AROUND: usize = 2;
/// A page this many device pixels or fewer is one bitmap at one pixel per
/// device pixel (a letter page at 5 px per point is 3060 × 3960, 48 MB).
const MAX_PIXELS: f32 = 3060. * 3960.;
/// A larger page gets a bitmap this many pixels, stretched to the page,
/// and a sharp bitmap of the part on screen on top of it. Then memory
/// follows the window's size, not the zoom.
const LARGE_PAGE_PIXELS: f32 = MAX_PIXELS / 2.;
/// How far the sharp part reaches past the screen, in logical pixels, so
/// a short scroll stays sharp.
const PART_MARGIN: f32 = 200.;
/// Parts, and pages at a new zoom, render once scroll and zoom have
/// stopped this long, so a zoom renders only its last size.
const SETTLE: Duration = Duration::from_millis(100);

/// How long the pointer rests on a DOI or a citation before its card
/// shows; quicker when a card shows already. A card stays this long after
/// the pointer leaves, so the pointer can reach it.
const HOVER_DELAY: Duration = Duration::from_millis(450);
const SWITCH_DELAY: Duration = Duration::from_millis(150);
const LINGER: Duration = Duration::from_millis(300);
/// A citation link's box grows by this much for the pointer, in points.
const CITATION_SLOP: f32 = 1.;
/// Pages checked under the pointer, from the one at the top of the screen.
const PAGES_ON_SCREEN: usize = 8;
/// How much ⌘-scrolling zooms: e raised to this times the pixels scrolled.
const ZOOM_PER_PIXEL: f32 = 0.005;

/// The paper's reference list, read once per tab.
pub enum ReferenceList {
    Reading,
    /// The file has no references section.
    Missing,
    Read(Arc<References>),
}

/// What a card is about.
#[derive(Debug, Clone, PartialEq)]
enum Subject {
    /// A DOI or arXiv ID printed on the page.
    Work(Identifier),
    /// An entry of the reference list, under an in-text citation or in the
    /// list itself.
    Reference { index: usize, citation: bool },
}

/// A place on a page that has a card.
#[derive(Debug, Clone, PartialEq)]
struct Spot {
    page: usize,
    /// One box per line, in PDF user space.
    lines: Vec<Rect>,
    subject: Subject,
}

/// The works a card went through: Back pops the last, and Related lists
/// the works related to the one shown.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CardTrail {
    pub works: Vec<Identifier>,
    pub related: bool,
}

impl CardTrail {
    /// Applies a card's own Show, Back, or Related.
    pub fn apply(&mut self, action: &CardAction) {
        match action {
            CardAction::Show(identifier) => {
                self.works.push(identifier.clone());
                self.related = false;
            }
            CardAction::Back => {
                self.works.pop();
                self.related = false;
            }
            CardAction::ToggleRelated => self.related = !self.related,
            CardAction::Reveal => {}
        }
    }
}

struct Popover {
    spot: Spot,
    trail: CardTrail,
    /// Clicked or used: it stays until a click elsewhere.
    pinned: bool,
}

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
    /// The bitmap's size in pixels.
    size: (u32, u32),
    image: Arc<RenderImage>,
}

/// What a page paints besides its bitmap, as boxes in the page's logical
/// pixels.
struct PageMarks {
    /// Highlights, search matches, and printed identifiers, under the ink.
    under_ink: Vec<AnyElement>,
    /// Those of them that a dark fill in the PDF would hide, over the ink.
    over_ink: Vec<AnyElement>,
    /// The selection, over the ink.
    selection: Vec<Div>,
    /// The box and target of the floating bar, when it belongs to the page.
    bar: Option<(Bounds<Pixels>, BarTarget)>,
}

/// The part of a large page on screen, one pixel per device pixel.
struct PartImage {
    /// The page's size in device pixels when the part was cut from it.
    page: (u32, u32),
    area: Area,
    image: Arc<RenderImage>,
}

/// What a bitmap is for.
#[derive(Clone, Copy)]
enum Target {
    Page,
    /// The sharp part on screen of a large page.
    Part(Area),
    /// The box of the pin with this id.
    Pin(usize, Area),
}

/// What the screen shows: where the list is scrolled to, how big the
/// pages are, and where the list is in the window. A change restarts the
/// wait for `SETTLE`.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct View {
    top: ListOffset,
    x: f32,
    scale: f32,
    device: f32,
    /// The list's bounds in the last frame. Read before the list lays out
    /// its pages, which borrows its state.
    bounds: Bounds<Pixels>,
}

/// Room left above a link's destination, in points, so the line it names
/// is not flush with the reader's controls.
const LANDING_ROOM: f32 = 8.;
/// The tint of a link's box, and of the link under the pointer, as the
/// opacity of the theme's link color. Pages stay white in Dark Mode, where
/// the link color is pale, so it needs more.
const LINK_TINT: [f32; 2] = [0.10, 0.24];
const LINK_TINT_HOVER: [f32; 2] = [0.22, 0.45];
/// What ⌘ does on a link in the PDF, in its tooltip.
const BESIDE_HINT: &str = if cfg!(target_os = "macos") {
    "\u{2318}-click to open beside"
} else {
    "Ctrl-click to open beside"
};
/// The tint of search matches, and of the match the user is on, as the
/// opacity of the theme's warning color, for light and dark.
const MATCH_TINT: [f32; 2] = [0.30, 0.40];
const CURRENT_MATCH_TINT: [f32; 2] = [0.60, 0.80];
/// The strongest tint over the ink that still lets the text through.
const MAX_OVER_INK: f32 = 0.55;
/// How long the mark beside a link's destination shows.
const LANDING_MARK: Duration = Duration::from_millis(1800);
/// The landing mark's distance from the page's left edge, and its height,
/// in points: about one line of a paper's body text.
const LANDING_INSET: f32 = 24.;
const LANDING_HEIGHT: f32 = 14.;

/// Where a link landed: the line the mark points at, in points below the
/// page's top edge. `count` restarts the mark's fade on each jump.
#[derive(Debug, Clone, Copy)]
struct Landing {
    page: usize,
    y: f32,
    count: usize,
}

/// The reader's place in its tab. The workspace sets it before each frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pane {
    pub width: f32,
    /// Another PDF, or another place in this one, shows beside it.
    pub split: bool,
    /// The keys, the menus, and the sidebar act on this pane.
    pub active: bool,
}

impl Default for Pane {
    fn default() -> Self {
        Self {
            width: 0.,
            split: false,
            active: true,
        }
    }
}

pub enum ReaderEvent {
    /// The user made, changed, or removed a highlight or a text box.
    AnnotationsChanged,
    /// A link was clicked with ⌘: its destination goes in the other pane.
    /// `top` is as in `LinkTarget::Page`.
    ShowBeside { page: usize, top: Option<f32> },
    /// The user works with this reader's pins, which take the click that
    /// would put its pane in use.
    Used,
}

impl EventEmitter<ReaderEvent> for Reader {}

pub struct Reader {
    pdf: Option<Pdf>,
    /// The PDF PDFium holds open, which the other pane may show too.
    document: Option<Arc<OpenDocument>>,
    /// Its bytes, when it is not read from the library's file.
    bytes: Option<Arc<[u8]>>,
    engine: Arc<Engine>,
    pub item_id: String,
    pub attachment_id: String,
    pub title: SharedString,
    state: State,
    zoom: Zoom,
    /// The zoom to go back to when the split ends, and the pages' sideways
    /// scroll at it. The panes of a split start at fit width, since half the
    /// room would cut the pages.
    zoom_alone: Option<(Zoom, f32)>,
    pane: Pane,
    /// The reader's width the fit-width zoom was made for.
    width: f32,
    /// Device pixels per logical pixel in the last frame.
    device: f32,
    list: ListState,
    /// How far the pages are scrolled sideways, in logical pixels, when
    /// the zoom makes them wider than the reader. The list scrolls up and
    /// down; the reader moves the pages sideways itself. The horizontal
    /// scroll bar shares it.
    scroll_x: Rc<Cell<f32>>,
    axis_lock: AxisLock,
    pages: HashMap<usize, PageImage>,
    rendering: HashSet<usize>,
    /// The sharp part on screen of each large page.
    parts: HashMap<usize, PartImage>,
    rendering_parts: HashSet<usize>,
    view: View,
    /// True once the view has not changed for `SETTLE`.
    settled: bool,
    visible: Range<usize>,
    /// The sidebar's Pages view.
    thumbnails: Thumbnails,
    /// The text of each page read so far, for selection and search.
    texts: HashMap<usize, Arc<Layout>>,
    /// This PDF's highlights and text boxes in the library, oldest first.
    annotations: Vec<Annotation>,
    /// True while the next click on a page places a text box.
    adding_text: bool,
    text_edit: Option<TextEdit>,
    /// The height of each text box in the last frame, in points.
    text_heights: Rc<RefCell<HashMap<String, f32>>>,
    selection: Option<Selection>,
    /// The selection whose bar an action closed. The bar shows again for
    /// another selection.
    bar_closed: Option<Selection>,
    /// The boxes pinned over the pages, the front one last.
    pins: Vec<Pin>,
    /// The page and box of each pin as saved last.
    saved_pins: Vec<(usize, Rect)>,
    /// The id of the newest pin.
    next_pin: usize,
    /// True while the next drag on a page draws a box to pin.
    pinning: bool,
    /// The drag of a box or its panel, until the button comes up.
    gesture: Option<Gesture>,
    /// The page the left button went down on, until it comes up.
    pressed: Option<usize>,
    /// Where the pointer was last during a drag over text.
    drag_at: Option<Point<Pixels>>,
    /// Focused when the user clicks a page, so ⌘C and ⇧⌘H reach the reader.
    focus: FocusHandle,
    /// The highlight the user clicked, and the copies of it underneath, or
    /// the text box; the bar recolors or removes them.
    active: Vec<String>,
    /// Where each page was in the window in the last frame, to turn mouse
    /// positions into page points.
    page_bounds: Rc<RefCell<HashMap<usize, Bounds<Pixels>>>>,
    /// The links of each page drawn so far, read with its text.
    links: HashMap<usize, Arc<Vec<Link>>>,
    /// The link the left button went down on, and its page. Letting go on
    /// it without a drag follows it.
    pressed_link: Option<(usize, Link)>,
    history: History,
    landing: Option<Landing>,
    fields: Option<Fields>,
    search: Search,
    /// True while Find is open in the controls.
    finding: bool,
    /// When the first page bitmap arrived, for `--bench`.
    pub first_page_at: Option<std::time::Instant>,
    /// The DOIs and arXiv IDs printed on each page read so far, with the
    /// boxes of their lines.
    printed: HashMap<usize, Vec<(Vec<Rect>, Identifier)>>,
    references: ReferenceList,
    /// Entries searched for since the tab opened, so each is asked once.
    searched: HashSet<usize>,
    searching: HashSet<usize>,
    popover: Option<Popover>,
    /// The spot the pointer rests on until its card shows.
    pending: Option<Spot>,
    pointer_in_card: bool,
    /// The References panel's open entry, and what its card went through.
    pub panel_entry: Option<(usize, CardTrail)>,
    _show: Option<Task<()>>,
    _hide: Option<Task<()>>,
    _settle: Option<Task<()>>,
    /// Scrolls the view while a drag is at its edge.
    _edge_scroll: Option<Task<()>>,
    /// Runs while a panel changes size or zoom.
    _pins_settle: Option<Task<()>>,
    _open: Task<()>,
    _references: Task<()>,
}

impl Reader {
    /// A library file opens asynchronously. A live revision has already
    /// opened successfully before it replaces the previous reader.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        pdf: Option<Pdf>,
        engine: Arc<Engine>,
        item_id: String,
        attachment_id: String,
        title: SharedString,
        source: Source,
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
        let (path, in_memory, document, bytes) = match source {
            Source::File(path) => (Some(path), false, None, None),
            Source::Copy(path) => (Some(path), true, None, None),
            Source::Live(shown) => (None, false, Some(shown.document), shown.bytes),
        };
        let (library, attachment) = (engine.clone(), attachment_id.clone());
        let open = match (pdf.clone(), path) {
            (Some(pdf), Some(path)) => cx.spawn(async move |this, cx| {
                let (opened, annotations, pinned) = cx
                    .background_executor()
                    .spawn(async move {
                        let annotations =
                            library.annotations(&attachment).unwrap_or_else(|error| {
                                eprintln!("paper-app: cannot read the highlights: {error}");
                                Vec::new()
                            });
                        let pinned = library.pinned_boxes(&attachment);
                        let path = std::path::Path::new(&path);
                        let opened = if in_memory {
                            std::fs::read(path)
                                .map_err(|error| paper_pdf::PdfError(error.to_string()))
                                .and_then(|bytes| pdf.open_snapshot(bytes.into()))
                        } else {
                            pdf.open(path)
                        }
                        .map(|(document, sizes)| {
                            let outline = pdf.outline(document).unwrap_or_default();
                            (OpenDocument::new(pdf, document), sizes, outline)
                        });
                        (opened, annotations, pinned)
                    })
                    .await;
                this.update(cx, |reader, cx| {
                    reader.annotations = annotations;
                    reader.load_pins(pinned);
                    reader.state = match opened {
                        Ok((document, sizes, outline)) => {
                            reader.list.reset(sizes.len());
                            if let Some((page, zoom)) = start {
                                if zoom > 0. && reader.pane.split {
                                    reader.zoom_alone = Some((Zoom::Scale(zoom), 0.));
                                } else if zoom > 0. {
                                    reader.zoom = Zoom::Scale(zoom);
                                }
                                reader.list.scroll_to(ListOffset {
                                    item_ix: page.min(sizes.len().saturating_sub(1)),
                                    offset_in_item: px(0.),
                                });
                            }
                            let id = document.id;
                            reader.document = Some(document);
                            State::Open {
                                document: id,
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
            _ => Task::ready(()),
        };
        let (library, attachment) = (engine.clone(), attachment_id.clone());
        let snapshot = bytes.clone();
        let references = cx.spawn(async move |this, cx| {
            // First what the file and the stored records say, then again
            // after the engine matched the works OpenAlex lists as cited.
            for resolve in [false, true] {
                let (library, attachment) = (library.clone(), attachment.clone());
                let bytes = snapshot.clone();
                let found = cx
                    .background_executor()
                    .spawn(async move {
                        if resolve {
                            library.resolve_references(&attachment).await
                        } else {
                            library.references(&attachment, bytes).await
                        }
                    })
                    .await;
                let done = this
                    .update(cx, |reader, cx| {
                        cx.notify();
                        match found {
                            Ok(Some(found)) => {
                                reader.references = ReferenceList::Read(Arc::new(found));
                                false
                            }
                            Ok(None) => {
                                reader.references = ReferenceList::Missing;
                                true
                            }
                            Err(error) => {
                                eprintln!("paper-app: cannot read the references: {error}");
                                if matches!(reader.references, ReferenceList::Reading) {
                                    reader.references = ReferenceList::Missing;
                                }
                                true
                            }
                        }
                    })
                    .unwrap_or(true);
                if done || snapshot.is_some() {
                    break;
                }
            }
        });
        // Cards show previews as they arrive.
        cx.observe(&works::works(cx), |_, _, cx| cx.notify())
            .detach();
        cx.on_release(|reader, cx| {
            reader.finish_text();
            for image in reader.pages.drain().map(|(_, page)| page.image) {
                cx.drop_image(image, None);
            }
            for image in reader.parts.drain().map(|(_, part)| part.image) {
                cx.drop_image(image, None);
            }
            for image in reader.pins.iter_mut().filter_map(Pin::take_image) {
                cx.drop_image(image, None);
            }
            reader.thumbnails.release(cx);
        })
        .detach();
        Self {
            state: if pdf.is_some() {
                State::Opening
            } else {
                State::Failed("PDFium is missing. Set PAPER_PDFIUM_DIR to its folder.".into())
            },
            pdf,
            document,
            bytes,
            engine,
            item_id,
            attachment_id,
            title,
            zoom: Zoom::FitWidth,
            zoom_alone: None,
            pane: Pane::default(),
            width: 0.,
            device: 1.,
            list,
            scroll_x: Rc::default(),
            axis_lock: AxisLock::default(),
            pages: HashMap::new(),
            rendering: HashSet::new(),
            parts: HashMap::new(),
            rendering_parts: HashSet::new(),
            view: View::default(),
            settled: false,
            visible: 0..0,
            thumbnails: Thumbnails::default(),
            texts: HashMap::new(),
            annotations: Vec::new(),
            adding_text: false,
            text_edit: None,
            text_heights: Rc::default(),
            selection: None,
            bar_closed: None,
            pins: Vec::new(),
            saved_pins: Vec::new(),
            next_pin: 0,
            pinning: false,
            gesture: None,
            pressed: None,
            drag_at: None,
            focus: cx.focus_handle(),
            active: Vec::new(),
            page_bounds: Rc::default(),
            links: HashMap::new(),
            pressed_link: None,
            history: History::default(),
            landing: None,
            fields: None,
            search: Search::default(),
            finding: false,
            first_page_at: None,
            printed: HashMap::new(),
            references: ReferenceList::Reading,
            searched: HashSet::new(),
            searching: HashSet::new(),
            popover: None,
            pending: None,
            pointer_in_card: false,
            panel_entry: None,
            _show: None,
            _hide: None,
            _settle: None,
            _pins_settle: None,
            _edge_scroll: None,
            _open: open,
            _references: references,
        }
    }

    /// The page just under the reader's controls, where reading starts, 0
    /// based.
    pub fn current_page(&self) -> usize {
        let tops = self.page_tops(self.device);
        let top = pan::content_y(&tops, self.list.logical_scroll_top());
        // A short final slide cannot scroll as far as the controls. At the
        // bottom, keep its number for the toolbar and the next presentation.
        let bottom = top + self.list.viewport_bounds().size.height;
        if top > Pixels::ZERO && tops.last().is_some_and(|end| bottom >= *end) {
            return self.page_count().saturating_sub(1);
        }
        pan::page_at(&tops, top + metrics::CONTROLS_CLEARANCE)
    }

    pub fn page_count(&self) -> usize {
        match &self.state {
            State::Open { sizes, .. } => sizes.len(),
            _ => 0,
        }
    }

    /// The zoom to remember for the paper: 0 means fit width.
    pub fn saved_zoom(&self) -> f32 {
        match (self.zoom, self.zoom_alone) {
            (Zoom::Scale(scale), _) | (Zoom::FitWidth, Some((Zoom::Scale(scale), _))) => scale,
            _ => 0.,
        }
    }

    /// Puts the reader in `pane`. A split starts at fit width, and the zoom
    /// from before comes back when it ends, unless the user zoomed since.
    pub fn set_pane(&mut self, pane: Pane) {
        let was = std::mem::replace(&mut self.pane, pane);
        if was.active && !pane.active {
            self.close_card();
        }
        let zoom = match (was.split, pane.split) {
            (false, true) if self.zoom != Zoom::FitWidth => {
                self.zoom_alone = Some((self.zoom, self.scroll_x.get()));
                Zoom::FitWidth
            }
            (true, false) => match self.zoom_alone.take() {
                Some((alone, x)) if self.zoom == Zoom::FitWidth => {
                    self.scroll_x.set(x);
                    alone
                }
                _ => return,
            },
            _ => return,
        };
        self.keep_line(|reader| reader.zoom = zoom);
    }

    /// Runs `change`, which gives the pages another size, and keeps the line
    /// under the reader's controls there.
    fn keep_line(&mut self, change: impl FnOnce(&mut Self)) {
        let before = self.page_tops(self.device);
        let top = pan::content_y(&before, self.list.logical_scroll_top());
        change(self);
        if self.page_count() == 0 {
            return;
        }
        let after = self.page_tops(self.device);
        // `remeasure_items` keeps the offset, which `scroll_to` then sets.
        self.list.remeasure_items(0..self.page_count());
        // The top of the first page stays the top.
        let y = if top <= Pixels::ZERO {
            Pixels::ZERO
        } else {
            let line = top + metrics::CONTROLS_CLEARANCE;
            pan::rezoom_y(&before, &after, gap_above(0), metrics::PAGE_GAP, line)
                - metrics::CONTROLS_CLEARANCE
        };
        self.list
            .scroll_to(pan::list_offset(&after, y.max(Pixels::ZERO)));
    }

    pub fn outline(&self) -> &[OutlineItem] {
        match &self.state {
            State::Open { outline, .. } => outline,
            _ => &[],
        }
    }

    /// Whether the PDF has no table of contents. One that is still opening
    /// may have one.
    pub fn lacks_outline(&self) -> bool {
        matches!(&self.state, State::Open { outline, .. } if outline.is_empty())
    }

    /// This PDF's highlights, notes, and text boxes, oldest first.
    pub fn annotations(&self) -> &[Annotation] {
        &self.annotations
    }

    /// Takes the annotations the user changed in the other pane.
    pub fn set_annotations(&mut self, annotations: Vec<Annotation>, cx: &mut Context<Self>) {
        self.annotations = annotations;
        self.active
            .retain(|id| self.annotations.iter().any(|a| &a.id == id));
        cx.notify();
    }

    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    #[cfg_attr(not(feature = "bench"), allow(dead_code))]
    pub fn scroll_by(&self, distance: Pixels) {
        self.list.scroll_by(distance);
    }

    /// Jumps to the top of `page` (0 based), and Back returns to where the
    /// reader was. The table of contents, the page field, and the sidebar's
    /// lists all jump through here.
    pub fn go_to_page(&mut self, page: usize, cx: &mut Context<Self>) {
        // The gap above the page shows too, as above the first page.
        let y = -f32::from(metrics::PAGE_GAP) / self.scale();
        self.land_at(Place { page, y }, cx);
    }

    /// Jumps so that `place` sits just under the reader's controls.
    fn land_at(&mut self, place: Place, cx: &mut Context<Self>) {
        let under = f32::from(metrics::CONTROLS_CLEARANCE) / self.scale();
        let y = place.y - under;
        self.jump_to(Place { y, ..place }, cx);
    }

    /// Jumps to `place` and remembers where the reader was, for Back.
    fn jump_to(&mut self, place: Place, cx: &mut Context<Self>) {
        self.history.record(self.place());
        self.scroll_to(place);
        cx.notify();
    }

    pub fn go_back(&mut self, cx: &mut Context<Self>) {
        if let Some(place) = self.history.back(self.place()) {
            self.scroll_to(place);
            cx.notify();
        }
    }

    pub fn go_forward(&mut self, cx: &mut Context<Self>) {
        if let Some(place) = self.history.forward(self.place()) {
            self.scroll_to(place);
            cx.notify();
        }
    }

    /// Where the top of the view is now.
    fn place(&self) -> Place {
        let top = self.list.logical_scroll_top();
        Place {
            page: top.item_ix,
            y: f32::from(top.offset_in_item - gap_above(top.item_ix)) / self.scale(),
        }
    }

    /// Puts `place` at the top of the view. It may be above its page, even
    /// on the page before.
    fn scroll_to(&self, place: Place) {
        let tops = self.page_tops(self.device);
        let page = place.page.min(self.page_count().saturating_sub(1));
        let y = tops.get(page).copied().unwrap_or_default()
            + gap_above(page)
            + px(place.y * self.scale());
        self.list
            .scroll_to(pan::list_offset(&tops, y.max(Pixels::ZERO)));
    }

    /// The link under a page point (PDF user space), the newest on top.
    pub fn link_at(&self, page: usize, x: f32, y: f32) -> Option<Link> {
        self.links
            .get(&page)?
            .iter()
            .rev()
            .find(|link| contains(link.rect, x, y))
            .cloned()
    }

    /// Follows a link clicked on `page`: an internal link jumps, a web link
    /// opens.
    fn follow(&mut self, page: usize, link: Link, window: &mut Window, cx: &mut Context<Self>) {
        match link.target {
            LinkTarget::Page { page, top } => self.show_destination(page, top, cx),
            LinkTarget::Uri(uri) => self.open_uri(&uri, page, link.rect, window, cx),
        }
    }

    /// Jumps to a link's destination and marks the line it names.
    pub fn show_destination(&mut self, page: usize, top: Option<f32>, cx: &mut Context<Self>) {
        let State::Open { sizes, .. } = &self.state else {
            return;
        };
        let Some(size) = sizes.get(page) else {
            return;
        };
        let Some(top) = top else {
            return self.go_to_page(page, cx);
        };
        let y = size.height - top;
        let count = self.landing.map_or(0, |landing| landing.count + 1);
        self.landing = Some(Landing { page, y, count });
        // Gone after its fade, so it does not flash again when the page
        // scrolls back into view.
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LANDING_MARK).await;
            this.update(cx, |reader, cx| {
                if reader.landing.is_some_and(|landing| landing.count == count) {
                    reader.landing = None;
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        let y = y - LANDING_ROOM;
        self.land_at(Place { page, y }, cx);
    }

    /// Every web link the user clicks opens through here, with the page and
    /// the box of the link. A link to a DOI or an arXiv paper pins the
    /// work's card at the link; any other link opens in the browser.
    pub fn open_uri(
        &mut self,
        uri: &str,
        page: usize,
        rect: Rect,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match Identifier::parse(uri) {
            Some(identifier) => self.show_card(
                Spot {
                    page,
                    lines: vec![rect],
                    subject: Subject::Work(identifier),
                },
                true,
                cx,
            ),
            None => cx.open_url(uri),
        }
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

    /// Zooms on the middle of the view: the keys, the menu, and the
    /// toolbar.
    pub fn zoom_by(&mut self, factor: f32, cx: &mut Context<Self>) {
        self.zoom_at(factor, None, cx);
    }

    /// Zooms on `anchor`, a window position such as the pointer's, or on
    /// the middle of the view.
    fn zoom_at(&mut self, factor: f32, anchor: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        let scale = (self.scale() * factor).clamp(metrics::MIN_ZOOM, metrics::MAX_ZOOM);
        self.set_zoom(Zoom::Scale(scale), anchor, cx);
    }

    pub fn fit_width(&mut self, cx: &mut Context<Self>) {
        self.set_zoom(Zoom::FitWidth, None, cx);
    }

    /// Changes the zoom and keeps the spot of the page at `anchor` (a
    /// window position, or the middle of the view) where it is, as far as
    /// the content reaches. Pages narrower than the view come to its middle.
    fn set_zoom(&mut self, zoom: Zoom, anchor: Option<Point<Pixels>>, cx: &mut Context<Self>) {
        if zoom == self.zoom {
            return;
        }
        if self.page_count() == 0 {
            self.zoom = zoom;
            cx.notify();
            return;
        }
        let view = self.list.viewport_bounds();
        let center = point(px(self.width / 2.), view.size.height / 2.);
        let at = anchor
            .map(|position| position - view.origin)
            .filter(|at| at.y >= Pixels::ZERO && at.y <= view.size.height)
            .unwrap_or(center);
        let before = self.page_tops(self.device);
        let y = pan::content_y(&before, self.list.logical_scroll_top()) + at.y;
        let page = pan::page_at(&before, y);
        let x = self.scroll_x.get() + f32::from(at.x);
        let old_page = self.page_columns(page);
        self.zoom = zoom;
        let after = self.page_tops(self.device);
        let new_page = self.page_columns(page);
        let y = pan::rezoom_y(&before, &after, gap_above(0), metrics::PAGE_GAP, y) - at.y;
        let x = match (old_page, new_page) {
            (Some(old), Some(new)) => pan::rezoom_x(x, old, new),
            _ => x,
        } - f32::from(at.x);
        // Not `remeasure`: it keeps the old offset as a fraction of the
        // page and scales the new one again.
        self.list.remeasure_items(0..self.page_count());
        self.scroll_view(x, y, &after, view.size.height);
        cx.notify();
    }

    /// A page's left edge and width in the scrolling content.
    fn page_columns(&self, page: usize) -> Option<(f32, f32)> {
        let State::Open { sizes, .. } = &self.state else {
            return None;
        };
        let width = page_box(*sizes.get(page)?, self.scale(), self.device).0;
        Some((self.page_left(width), width))
    }

    /// The left edge of a page `width` wide in the scrolling content.
    fn page_left(&self, width: f32) -> f32 {
        let margin = f32::from(metrics::PAGE_MARGIN);
        pan::page_left(self.content_width(), width, margin, self.device)
    }

    /// Puts the view's top left at `(x, y)` in the content, kept inside
    /// the content. `tops` are the rows from `page_tops`.
    fn scroll_view(&mut self, x: f32, y: Pixels, tops: &[Pixels], height: Pixels) {
        let end = tops.last().copied().unwrap_or_default() - height;
        let y = y.min(end).max(Pixels::ZERO);
        self.list.scroll_to(pan::list_offset(tops, y));
        self.scroll_x.set(x.clamp(0., self.max_scroll_x()));
    }

    /// How far the pages can scroll sideways.
    fn max_scroll_x(&self) -> f32 {
        (self.content_width() - self.width).max(0.)
    }

    /// A scroll over the pages, before the list sees it. ⌘ zooms on the
    /// pointer. Otherwise the gesture keeps one axis: up and down go to the
    /// list, and sideways moves the pages here. Returns whether the event
    /// is used up, so the list does not scroll too.
    fn scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) -> bool {
        // The list's own line height, so a wheel notch scrolls as far
        // either way.
        let delta = event.delta.pixel_delta(px(20.));
        if event.modifiers.secondary(cx) {
            // A notch of a wheel is about 10 %.
            let factor = (f32::from(delta.y) * ZOOM_PER_PIXEL).exp();
            if factor != 1. {
                self.zoom_at(factor, Some(event.position), cx);
            }
            return true;
        }
        match self
            .axis_lock
            .step(delta, event.touch_phase, Instant::now())
        {
            Step::Vertical => false,
            Step::Undecided => true,
            Step::Horizontal(dx) => {
                let x = (self.scroll_x.get() - f32::from(dx)).clamp(0., self.max_scroll_x());
                if x != self.scroll_x.get() {
                    self.scroll_x.set(x);
                    cx.notify();
                }
                true
            }
        }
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

    /// Renders a page at `size` pixels, or for a part or a pin, only its
    /// area.
    fn request(&mut self, page: usize, size: (u32, u32), target: Target, cx: &mut Context<Self>) {
        let (
            Some(pdf),
            State::Open {
                document, sizes, ..
            },
        ) = (self.pdf.clone(), &self.state)
        else {
            return;
        };
        let page_size = sizes[page];
        let cached = self.texts.get(&page).cloned();
        let document = *document;
        let area = match target {
            Target::Page => {
                self.rendering.insert(page);
                None
            }
            Target::Part(area) => {
                self.rendering_parts.insert(page);
                Some(area)
            }
            Target::Pin(_, area) => Some(area),
        };
        cx.spawn(async move |this, cx| {
            let (image, content) = cx
                .background_executor()
                .spawn(async move {
                    let bitmap = match area {
                        Some(area) => pdf.render_region(document, page, size.0, size.1, area),
                        None => pdf.render(document, page, size.0, size.1),
                    };
                    let content = cached.is_none().then(|| pdf.text(document, page));
                    let image = bitmap.map(|mut bitmap| {
                        // PDFKit's glyphs have their full weight already.
                        if bitmap.renderer == Renderer::Pdfium
                            && let Some(chars) = cached
                                .as_deref()
                                .or_else(|| content.as_ref()?.as_ref().ok())
                        {
                            let origin = area.map_or((0, 0), |area| (area.x, area.y));
                            strengthen_ink(&mut bitmap, page_size, size, origin, chars);
                        }
                        clear_white(&mut bitmap);
                        to_image(bitmap)
                    });
                    let content = content.map(|chars| (chars, pdf.links(document, page)));
                    (image, content)
                })
                .await;
            this.update(cx, |reader, cx| {
                if let Some((chars, links)) = content {
                    reader.cache_text(page, chars, links);
                }
                match target {
                    Target::Page => _ = reader.rendering.remove(&page),
                    Target::Part(_) => _ = reader.rendering_parts.remove(&page),
                    Target::Pin(..) => {}
                }
                let old = match (image, target) {
                    (Ok(image), Target::Pin(id, area)) => {
                        reader.set_pin_image(id, size, area, image)
                    }
                    (Ok(image), Target::Part(area)) => {
                        let part = PartImage {
                            page: size,
                            area,
                            image,
                        };
                        reader.parts.insert(page, part).map(|old| old.image)
                    }
                    (Ok(image), Target::Page) => {
                        reader
                            .first_page_at
                            .get_or_insert_with(std::time::Instant::now);
                        let new = PageImage { size, image };
                        reader.pages.insert(page, new).map(|old| old.image)
                    }
                    (Err(error), _) => {
                        eprintln!("paper-app: page {page}: {error}");
                        None
                    }
                };
                if let Some(old) = old {
                    cx.drop_image(old, None);
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The part of a page to render sharp: what the view showed of it in
    /// the last frame and `PART_MARGIN` around it, in the page's device
    /// pixels. `None` when the page was off screen, or when the part drawn
    /// already covers what shows.
    fn wanted_part(&self, index: usize, page: (u32, u32), device: f32) -> Option<Area> {
        let bounds = *self.page_bounds.borrow().get(&index)?;
        let shown = bounds.intersect(&self.view.bounds);
        let at = |x: Pixels, origin: Pixels| f32::from(x - origin) * device;
        let (left, top) = (
            at(shown.left(), bounds.left()),
            at(shown.top(), bounds.top()),
        );
        let (right, bottom) = (
            at(shown.right(), bounds.left()),
            at(shown.bottom(), bounds.top()),
        );
        let area = |margin: f32| {
            let margin = margin * device;
            let x = (left - margin).max(0.).floor() as u32;
            let y = (top - margin).max(0.).floor() as u32;
            let right = (right + margin).min(page.0 as f32).ceil() as u32;
            let bottom = (bottom + margin).min(page.1 as f32).ceil() as u32;
            (right > x && bottom > y).then(|| Area {
                x,
                y,
                width: right - x,
                height: bottom - y,
            })
        };
        let shown = area(0.)?;
        let covered = self.parts.get(&index).is_some_and(|part| {
            let drawn = part.area;
            part.page == page
                && drawn.x <= shown.x
                && drawn.y <= shown.y
                && drawn.x + drawn.width >= shown.x + shown.width
                && drawn.y + drawn.height >= shown.y + shown.height
        });
        if covered { None } else { area(PART_MARGIN) }
    }

    fn cache_text(
        &mut self,
        page: usize,
        chars: paper_pdf::Result<Layout>,
        links: paper_pdf::Result<Vec<Link>>,
    ) {
        match chars {
            Ok(chars) => {
                let printed = text::identifiers(&chars)
                    .into_iter()
                    .map(|(range, identifier)| (text::line_rects(&chars, range), identifier))
                    .filter(|(lines, _)| !lines.is_empty())
                    .collect();
                self.printed.insert(page, printed);
                self.texts.insert(page, Arc::new(chars));
            }
            Err(error) => eprintln!("paper-app: text of page {page}: {error}"),
        }
        match links {
            Ok(links) => {
                self.links.insert(page, Arc::new(links));
            }
            Err(error) => eprintln!("paper-app: links of page {page}: {error}"),
        }
    }

    /// A window position as a point in the page's PDF user space, through
    /// where the page was drawn in the last frame.
    fn page_point(&self, page: usize, position: Point<Pixels>) -> Option<(f32, f32)> {
        let State::Open { sizes, .. } = &self.state else {
            return None;
        };
        let size = *sizes.get(page)?;
        let bounds = *self.page_bounds.borrow().get(&page)?;
        let local = position - bounds.origin;
        Some((
            f32::from(local.x) / f32::from(bounds.size.width) * size.width,
            size.height - f32::from(local.y) / f32::from(bounds.size.height) * size.height,
        ))
    }

    /// One click puts the caret down for a drag, two select a word, three a
    /// line. With Shift, a click moves the end of the selection to it.
    fn mouse_down(
        &mut self,
        page: usize,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        window.focus(&self.focus, cx);
        self.close_card();
        self.close_text(cx);
        self.active.clear();
        self.pressed = None;
        self.pressed_link = None;
        self.bar_closed = None;
        if event.click_count == 1
            && event.modifiers.shift
            && let Some(selection) = self.selection
            && let Some(focus) = self.caret_at(page, event.position, None)
        {
            // The far end stays, so a word or a line stays whole.
            let (start, end) = selection.ends();
            let anchor = if focus < start {
                end
            } else if focus > end {
                start
            } else {
                selection.anchor
            };
            self.selection = Some(Selection { anchor, focus });
            self.pressed = Some(page);
            cx.notify();
            return;
        }
        self.selection = None;
        let point = self.page_point(page, event.position);
        // A drag from a link still selects its text; only a click follows it.
        self.pressed_link = point
            .filter(|_| event.click_count == 1)
            .and_then(|(x, y)| self.link_at(page, x, y))
            .map(|link| (page, link));
        let (Some((x, y)), Some(layout)) = (point, self.texts.get(&page)) else {
            cx.notify();
            return;
        };
        let range = match event.click_count {
            1 => {
                self.pressed = Some(page);
                layout.caret_at(x, y, None).map(|caret| caret..caret)
            }
            2 => layout.char_at(x, y).map(|at| text::word_at(layout, at)),
            _ => layout.char_at(x, y).map(|at| layout.line_at(at)),
        };
        self.selection = range.map(|range| Selection::on(page, range));
        // With ⌘, a drag draws a box to pin. A click does what it always
        // does.
        if event.click_count == 1 && event.modifiers.secondary(cx) {
            self.draw_box(page, event.position, cx);
        }
        cx.notify();
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.pressed.is_none() {
            if event.pressed_button.is_none() {
                self.hover(event.position, cx);
            }
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            // The button came up where the reader did not see it.
            self.pressed = None;
            cx.notify();
            return;
        }
        if self.selection.is_some() {
            self.select_to(event.position, cx);
        }
    }

    /// Ends a drag. A click without a drag selects nothing; on a link it
    /// follows the link, and on a highlight it shows the bar for that
    /// highlight.
    fn mouse_up(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        let pressed = self.pressed.take();
        let link = self.pressed_link.take();
        self.drag_at = None;
        if pressed.is_none() && link.is_none() {
            return;
        }
        if self.has_selection() {
            cx.notify();
            return;
        }
        self.selection = None;
        if let Some((page, link)) = link
            && self
                .page_point(page, event.position)
                .is_some_and(|(x, y)| contains(link.rect, x, y))
        {
            match link.target {
                LinkTarget::Page { page, top } if event.modifiers.secondary(cx) => {
                    cx.emit(ReaderEvent::ShowBeside { page, top })
                }
                _ => self.follow(page, link, window, cx),
            }
        } else if let Some(page) = pressed {
            self.active = self
                .page_point(page, event.position)
                .map(|(x, y)| markup::highlights_at(&self.annotations, page, x, y))
                .unwrap_or_default();
            // A click on a printed DOI pins its card.
            if self.active.is_empty()
                && let Some(spot) = self.spot_under(event.position)
                && matches!(spot.subject, Subject::Work(_))
            {
                self.show_card(spot, true, cx);
            }
        }
        cx.notify();
    }

    /// A click on the gray around the pages clears the selection.
    fn clear_marks(&mut self, cx: &mut Context<Self>) {
        self.close_text(cx);
        if self.selection.is_some() || !self.active.is_empty() || self.popover.is_some() {
            self.close_card();
            self.selection = None;
            self.active.clear();
            cx.notify();
        }
    }

    pub fn references(&self) -> &ReferenceList {
        &self.references
    }

    /// Whether a Crossref search for entry `index` is running.
    pub fn is_searching(&self, index: usize) -> bool {
        self.searching.contains(&index)
    }

    /// The page and point under a window position, among the pages drawn
    /// in the last frame.
    fn point_under(&self, position: Point<Pixels>) -> Option<(usize, f32, f32)> {
        let top = self.current_page();
        let bounds = self.page_bounds.borrow();
        let page = (top..(top + PAGES_ON_SCREEN).min(self.page_count()))
            .find(|page| bounds.get(page).is_some_and(|b| b.contains(&position)))?;
        drop(bounds);
        let (x, y) = self.page_point(page, position)?;
        Some((page, x, y))
    }

    /// The citation, printed identifier, or reference entry under a window
    /// position, in that order.
    fn spot_under(&self, position: Point<Pixels>) -> Option<Spot> {
        let (page, x, y) = self.point_under(position)?;
        let inside = |rect: &Rect, slop: f32| {
            (rect.left - slop..=rect.right + slop).contains(&x)
                && (rect.bottom - slop..=rect.top + slop).contains(&y)
        };
        let references = match &self.references {
            ReferenceList::Read(references) => Some(references),
            _ => None,
        };
        if let Some(citation) = references
            .into_iter()
            .flat_map(|r| &r.citations)
            .find(|c| c.page_index as usize == page && inside(&page_rect(&c.rect), CITATION_SLOP))
        {
            return Some(Spot {
                page,
                lines: vec![page_rect(&citation.rect)],
                subject: Subject::Reference {
                    index: citation.reference as usize,
                    citation: true,
                },
            });
        }
        if let Some((lines, identifier)) = self
            .printed
            .get(&page)
            .into_iter()
            .flatten()
            .find(|(lines, _)| lines.iter().any(|line| inside(line, 0.)))
        {
            return Some(Spot {
                page,
                lines: lines.clone(),
                subject: Subject::Work(identifier.clone()),
            });
        }
        let reference = references
            .into_iter()
            .flat_map(|r| &r.references)
            .find(|reference| {
                reference.parts.iter().any(|part| {
                    part.page_index as usize == page && inside(&page_rect(&part.rect), 0.)
                })
            })?;
        Some(Spot {
            page,
            lines: reference
                .parts
                .iter()
                .filter(|part| part.page_index as usize == page)
                .map(|part| page_rect(&part.rect))
                .collect(),
            subject: Subject::Reference {
                index: reference.index as usize,
                citation: false,
            },
        })
    }

    /// The pointer moved over the pages without a button down: a card
    /// shows after the pointer rests on its spot, and goes after it leaves.
    fn hover(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let spot = self.spot_under(position);
        if spot.is_some() && spot.as_ref() == self.popover.as_ref().map(|p| &p.spot) {
            self.pending = None;
            self._show = None;
            self._hide = None;
            return;
        }
        let Some(spot) = spot else {
            self.pending = None;
            self._show = None;
            self.schedule_hide(cx);
            return;
        };
        if self.pending.as_ref() == Some(&spot) {
            return;
        }
        self.pending = Some(spot.clone());
        let delay = if self.popover.is_some() {
            SWITCH_DELAY
        } else {
            HOVER_DELAY
        };
        self._show = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            this.update(cx, |reader, cx| {
                if reader.pending.as_ref() == Some(&spot) {
                    reader.pending = None;
                    reader.show_card(spot, false, cx);
                }
            })
            .ok();
        }));
    }

    fn schedule_hide(&mut self, cx: &mut Context<Self>) {
        if self
            .popover
            .as_ref()
            .is_none_or(|popover| popover.pinned || self.pointer_in_card)
            || self._hide.is_some()
        {
            return;
        }
        self._hide = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LINGER).await;
            this.update(cx, |reader, cx| {
                reader._hide = None;
                if !reader.pointer_in_card
                    && reader
                        .popover
                        .as_ref()
                        .is_some_and(|popover| !popover.pinned)
                {
                    reader.close_card();
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    fn show_card(&mut self, spot: Spot, pinned: bool, cx: &mut Context<Self>) {
        self._hide = None;
        match &mut self.popover {
            Some(popover) if popover.spot == spot => popover.pinned |= pinned,
            _ => {
                self.pointer_in_card = false;
                self.popover = Some(Popover {
                    spot: spot.clone(),
                    trail: CardTrail::default(),
                    pinned,
                });
            }
        }
        if let Subject::Reference { index, .. } = spot.subject {
            self.search_entry(index, cx);
        }
        cx.notify();
    }

    fn close_card(&mut self) {
        self.popover = None;
        self.pending = None;
        self.pointer_in_card = false;
        self._show = None;
        self._hide = None;
    }

    fn card_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        self.pointer_in_card = hovered;
        if hovered {
            self._hide = None;
        } else {
            self.schedule_hide(cx);
        }
    }

    fn popover_action(&mut self, action: CardAction, cx: &mut Context<Self>) {
        let Some(popover) = &mut self.popover else {
            return;
        };
        popover.pinned = true;
        popover.trail.apply(&action);
        if let (CardAction::Reveal, Subject::Reference { index, .. }) =
            (&action, &popover.spot.subject)
        {
            let index = *index;
            self.close_card();
            self.reveal_entry(index, cx);
        }
        cx.notify();
    }

    /// The References panel's card asked for something.
    pub fn panel_action(&mut self, action: CardAction, cx: &mut Context<Self>) {
        let Some((index, trail)) = &mut self.panel_entry else {
            return;
        };
        trail.apply(&action);
        if matches!(action, CardAction::Reveal) {
            let index = *index;
            self.reveal_entry(index, cx);
        }
        cx.notify();
    }

    /// Opens or closes entry `index` in the References panel.
    pub fn toggle_panel_entry(&mut self, index: usize, cx: &mut Context<Self>) {
        self.panel_entry = match &self.panel_entry {
            Some((open, _)) if *open == index => None,
            _ => {
                self.search_entry(index, cx);
                Some((index, CardTrail::default()))
            }
        };
        cx.notify();
    }

    /// Scrolls to the page where entry `index` is printed.
    fn reveal_entry(&mut self, index: usize, cx: &mut Context<Self>) {
        let ReferenceList::Read(references) = &self.references else {
            return;
        };
        if let Some(part) = references
            .references
            .get(index)
            .and_then(|reference| reference.parts.first())
        {
            self.go_to_page(part.page_index.max(0) as usize, cx);
        }
    }

    /// Asks Crossref about an entry with no identifier yet, once per tab,
    /// as `docs/research/references.md` decided: only for an entry the
    /// user points at.
    fn search_entry(&mut self, index: usize, cx: &mut Context<Self>) {
        let ReferenceList::Read(references) = &self.references else {
            return;
        };
        let unresolved = references
            .references
            .get(index)
            .is_some_and(|reference| reference.found_by == ReferenceSource::Unresolved);
        if !unresolved || !self.searched.insert(index) {
            return;
        }
        self.searching.insert(index);
        let (engine, attachment) = (self.engine.clone(), self.attachment_id.clone());
        let snapshot = self.bytes.clone();
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move {
                    engine
                        .search_reference(&attachment, index as u32, snapshot)
                        .await
                })
                .await;
            this.update(cx, |reader, cx| {
                reader.searching.remove(&index);
                match found {
                    Ok(reference) => {
                        if let ReferenceList::Read(references) = &mut reader.references
                            && let Some(old) = Arc::make_mut(references).references.get_mut(index)
                        {
                            *old = reference;
                        }
                    }
                    Err(error) => eprintln!("paper-app: cannot look up reference {index}: {error}"),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// The card over the page, when it belongs to `page`: its anchor box in
    /// the page's logical pixels and the card.
    fn page_card(
        &self,
        page: usize,
        to_box: &dyn Fn(Rect) -> Bounds<Pixels>,
        cx: &mut Context<Self>,
    ) -> Option<(Bounds<Pixels>, Stateful<Div>)> {
        let popover = self
            .popover
            .as_ref()
            .filter(|popover| popover.spot.page == page)?;
        let anchor = union(
            &popover
                .spot
                .lines
                .iter()
                .map(|line| to_box(*line))
                .collect::<Vec<_>>(),
        )?;
        let (reference, citation) = match (&popover.spot.subject, &self.references) {
            (Subject::Reference { index, citation }, ReferenceList::Read(references)) => {
                (references.references.get(*index), *citation)
            }
            _ => (None, false),
        };
        let identifier =
            popover
                .trail
                .works
                .last()
                .cloned()
                .or_else(|| match &popover.spot.subject {
                    Subject::Work(identifier) => Some(identifier.clone()),
                    Subject::Reference { .. } => reference.and_then(works::reference_identifier),
                });
        let on_trail = !popover.trail.works.is_empty();
        let card = Card {
            reference: reference.filter(|_| !on_trail),
            show_entry: citation,
            identifier,
            can_back: on_trail,
            related_open: popover.trail.related,
            searching: reference.is_some_and(|r| self.searching.contains(&(r.index as usize))),
            can_reveal: citation && !on_trail,
            labels: true,
        };
        let this = cx.entity().downgrade();
        let handler: CardHandler = Rc::new(move |action, _, cx| {
            this.update(cx, |reader, cx| reader.popover_action(action, cx))
                .ok();
        });
        let card = works::card(card, true, handler, cx).occlude().on_hover(
            cx.listener(|reader, hovered: &bool, _, cx| reader.card_hovered(*hovered, cx)),
        );
        Some((anchor, card))
    }

    /// A color dot in the bar: it highlights the selection, or recolors the
    /// clicked highlight or text box.
    pub fn pick(&mut self, swatch: usize, cx: &mut Context<Self>) {
        if self.active_text().is_some() {
            self.color_text(swatch, cx);
            return;
        }
        cx.set_global(LastColor(swatch));
        if self.active.is_empty() {
            self.highlight(swatch, cx);
        } else {
            self.recolor(&self.active.clone(), swatch, cx);
        }
    }

    /// Takes the bar off the selection, which stays selected.
    pub fn close_bar(&mut self, cx: &mut Context<Self>) {
        self.bar_closed = self.selection;
        cx.notify();
    }

    fn recolor(&mut self, ids: &[String], swatch: usize, cx: &mut Context<Self>) {
        let patch = AnnotationPatch {
            color: Some(markup::SWATCHES[swatch].hex.to_string()),
            ..AnnotationPatch::default()
        };
        for id in ids {
            match self.engine.update_annotation(id, &patch) {
                Ok(updated) => {
                    if let Some(old) = self.annotations.iter_mut().find(|old| &old.id == id) {
                        *old = updated;
                    }
                }
                Err(error) => eprintln!("paper-app: cannot change the highlight: {error}"),
            }
        }
        cx.emit(ReaderEvent::AnnotationsChanged);
        cx.notify();
    }

    /// Highlight Selection (⇧⌘H): the last color picked.
    pub fn highlight_selection(&mut self, cx: &mut Context<Self>) {
        self.highlight(markup::last_color(cx), cx);
    }

    /// Saves the selection as a highlight in the library, one on each page
    /// it has text on: one quad per line and the page text around it. No
    /// text gets two layers of ink: a selection inside a highlight recolors
    /// that highlight, and one that touches highlights and goes past them
    /// becomes one highlight with all of their text and comments.
    fn highlight(&mut self, swatch: usize, cx: &mut Context<Self>) {
        self.with_selected_text(cx, move |reader, cx| {
            for part in reader.selected() {
                reader.highlight_on(part, swatch, cx);
            }
        });
    }

    fn highlight_on(&mut self, part: Selected, swatch: usize, cx: &mut Context<Self>) {
        let Selected {
            page,
            layout,
            mut ranges,
        } = part;
        let mut touched = self.highlights_on(page, &layout, &ranges);
        if let [highlight] = touched[..]
            && ranges
                .iter()
                .all(|range| markup::covers(highlight, &layout[range.clone()]))
        {
            let id = highlight.id.clone();
            self.selection = None;
            self.recolor(&[id], swatch, cx);
            return;
        }
        // The cells of a table's column stay as they are.
        if let [range] = &mut ranges[..] {
            *range = markup::grow(&touched, &layout, range.clone());
        }
        // Comments join in the order of the text.
        touched.sort_by_key(|highlight| markup::start(highlight, &layout));
        let comments: Vec<&str> = touched
            .iter()
            .filter_map(|highlight| highlight.comment.as_deref())
            .collect();
        let lines: Vec<Rect> = ranges
            .iter()
            .flat_map(|range| text::line_rects(&layout, range.clone()))
            .collect();
        // As a person would type it, and on one line.
        let selected = self.selected_text(&[Selected {
            page,
            layout: layout.clone(),
            ranges: ranges.clone(),
        }]);
        let (Some(first), Some(last)) = (ranges.first(), ranges.last()) else {
            return;
        };
        if lines.is_empty() || selected.is_empty() {
            return;
        }
        let words: Vec<&str> = selected.split_whitespace().collect();
        let new = NewAnnotation {
            attachment_id: self.attachment_id.clone(),
            kind: AnnotationKind::Highlight,
            page_index: page as i32,
            quads: lines.into_iter().map(markup::quad).collect(),
            rect: None,
            color: markup::SWATCHES[swatch].hex.to_string(),
            selected_text: Some(words.join(" ")),
            comment: (!comments.is_empty()).then(|| comments.join("\n\n")),
            text_before: Some(text::text_in(
                &layout,
                first.start.saturating_sub(CONTEXT)..first.start,
            )),
            text_after: Some(text::text_in(&layout, last.end..last.end + CONTEXT)),
        };
        let replaced: Vec<String> = touched.iter().map(|old| old.id.clone()).collect();
        // The new one first: if it cannot be saved, the old ones stay.
        match self.engine.create_annotation(&new) {
            Ok(annotation) => {
                self.annotations.push(annotation);
                self.delete_highlights(&replaced, cx);
            }
            Err(error) => eprintln!("paper-app: cannot save the highlight: {error}"),
        }
    }

    /// The highlights of `page` that the characters in `ranges` touch.
    fn highlights_on(
        &self,
        page: usize,
        layout: &Layout,
        ranges: &[Range<usize>],
    ) -> Vec<&Annotation> {
        let mut touched: Vec<&Annotation> = Vec::new();
        for range in ranges {
            for highlight in markup::highlights_on(&self.annotations, page, &layout[range.clone()])
            {
                if !touched.iter().any(|known| known.id == highlight.id) {
                    touched.push(highlight);
                }
            }
        }
        touched
    }

    /// What Remove takes away: the clicked highlight or text box, or the
    /// highlights the selection touches.
    fn picked_highlights(&self) -> Vec<String> {
        if !self.has_selection() {
            return self.active.clone();
        }
        self.selected()
            .iter()
            .flat_map(|part| self.highlights_on(part.page, &part.layout, &part.ranges))
            .map(|highlight| highlight.id.clone())
            .collect()
    }

    /// Removes the picked highlights or text box. A comment is text the user
    /// wrote, and so is a text box, so one with text goes only after a yes.
    pub fn remove_highlight(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Saves a new box, and drops an empty one.
        self.close_text(cx);
        let ids = self.picked_highlights();
        let text_box = self.active_text().is_some();
        let comments: Vec<String> = self
            .annotations
            .iter()
            .filter(|annotation| ids.contains(&annotation.id))
            .filter_map(|annotation| annotation.comment.as_deref())
            .map(|comment| format!("\u{201c}{}\u{201d}", comment.trim()))
            .collect();
        if comments.is_empty() {
            self.delete_highlights(&ids, cx);
            return;
        }
        let title = match (ids.len(), comments.len()) {
            _ if text_box => "Delete the text box?".to_string(),
            (1, _) => "Remove the highlight and its comment?".to_string(),
            (count, 1) => format!("Remove {count} highlights and a comment?"),
            (count, comments) => format!("Remove {count} highlights and {comments} comments?"),
        };
        let this = cx.entity().downgrade();
        crate::paper_dialogs::confirm(
            title,
            format!(
                "{}\n\nYou can\u{2019}t undo this action.",
                comments.join("\n")
            ),
            if text_box { "Delete" } else { "Remove" },
            ButtonVariant::Danger,
            window,
            cx,
            move |_, cx| {
                _ = this.update(cx, |reader, cx| reader.delete_highlights(&ids, cx));
            },
        );
    }

    fn delete_highlights(&mut self, ids: &[String], cx: &mut Context<Self>) {
        for id in ids {
            match self.engine.delete_annotation(id) {
                Ok(()) => self.annotations.retain(|annotation| &annotation.id != id),
                Err(error) => eprintln!("paper-app: cannot remove the annotation: {error}"),
            }
        }
        self.active.clear();
        self.selection = None;
        cx.emit(ReaderEvent::AnnotationsChanged);
        cx.notify();
    }

    /// The highlights and the selection on a page, and the floating bar
    /// when it belongs to this page. `ink` is the bitmap they are drawn
    /// with.
    fn page_marks(
        &self,
        page: usize,
        size: PageSize,
        page_box: (f32, f32),
        ink: Option<Ink>,
        cx: &App,
    ) -> PageMarks {
        let to_box = |line: Rect| to_box(line, size, page_box);
        let mark = |bounds: Bounds<Pixels>, color: Hsla| {
            div()
                .absolute()
                .left(bounds.origin.x)
                .top(bounds.origin.y)
                .w(bounds.size.width)
                .h(bounds.size.height)
                .bg(color)
        };
        let covered = |line: &Bounds<Pixels>| is_covered(ink, *line);
        let (mut under_ink, mut over_ink) = (Vec::new(), Vec::new());
        let mut place = |over: bool, mark: AnyElement| {
            let layer = if over { &mut over_ink } else { &mut under_ink };
            layer.push(mark);
        };
        let mut selection = Vec::new();
        let mut bar = None;
        // A hairline under each printed DOI, so the reader sees it is live.
        let underline = cx.theme().link.opacity(0.55);
        for (lines, _) in self.printed.get(&page).into_iter().flatten() {
            for line in lines {
                let line = to_box(*line);
                let over = covered(&line);
                let color = if over { pale(underline) } else { underline };
                place(
                    over,
                    div()
                        .absolute()
                        .left(line.origin.x)
                        .top(line.bottom() - px(1.))
                        .w(line.size.width)
                        .h(px(1.))
                        .bg(color)
                        .into_any_element(),
                );
            }
        }
        if let Some(popover) = self.popover.as_ref().filter(|p| p.spot.page == page) {
            let tint = cx.theme().link.opacity(0.14);
            for line in popover.spot.lines.iter().map(|line| to_box(*line)) {
                let over = covered(&line);
                let tint = if over { pale(tint) } else { tint };
                place(over, mark(line, tint).into_any_element());
            }
        }
        for annotation in &self.annotations {
            // Text boxes are drawn on their own; only their bar is here. It
            // would be in the way of a drag.
            if annotation.kind == AnnotationKind::Text
                && annotation.page_index as usize == page
                && self.active.first() == Some(&annotation.id)
                && self.gesture.is_none()
            {
                let target = BarTarget::TextBox {
                    color: annotation.color.clone(),
                };
                bar = Some((to_box(page_rect(&annotation.rect)), target));
            }
            if annotation.kind != AnnotationKind::Highlight
                || annotation.page_index as usize != page
            {
                continue;
            }
            let lines: Vec<Bounds<Pixels>> = annotation
                .quads
                .iter()
                .map(|quad| to_box(markup::quad_rect(quad)))
                .collect();
            let color = markup::color(&annotation.color);
            for (at, line) in lines.iter().enumerate() {
                let over = covered(line);
                let stroke = markup::stroke(*line, &annotation.id, at, color, over);
                place(over, stroke.into_any_element());
            }
            if self.active.first() == Some(&annotation.id) {
                let target = BarTarget::Highlight {
                    color: annotation.color.clone(),
                };
                bar = union(&lines).map(|bounds| (bounds, target));
            }
        }
        if let Some(chars) = self.texts.get(&page) {
            let theme = cx.theme();
            let (warning, dark) = (theme.warning, usize::from(theme.mode.is_dark()));
            for (at, found) in self.search.matches.iter().enumerate() {
                if found.page != page {
                    continue;
                }
                let current = self.search.current == Some(at);
                let tint = if current {
                    CURRENT_MATCH_TINT
                } else {
                    MATCH_TINT
                };
                for line in text::line_rects(chars, found.range.clone()) {
                    let line = to_box(line);
                    let over = covered(&line);
                    let color = if over {
                        pale(warning).opacity(tint[1].min(MAX_OVER_INK))
                    } else {
                        warning.opacity(tint[dark])
                    };
                    place(over, mark(line, color).rounded(px(2.)).into_any_element());
                }
            }
        }
        if let Some(part) = self.selected_on(page) {
            // On whole device pixels: two lines that meet share an edge,
            // with no seam between them.
            let snap = |at: Pixels| px((f32::from(at) * self.device).round() / self.device);
            let lines: Vec<Bounds<Pixels>> = part
                .layout
                .rects(&part.ranges)
                .into_iter()
                .map(to_box)
                .map(|line| {
                    Bounds::from_corners(
                        point(snap(line.left()), snap(line.top())),
                        point(snap(line.right()), snap(line.bottom())),
                    )
                })
                .collect();
            let color = cx.theme().selection;
            selection.extend(lines.iter().map(|line| mark(*line, color)));
            // The bar is where the selection ends.
            let ends_here = self
                .selection
                .is_some_and(|selection| selection.focus.page == page);
            if self.pressed.is_none() && ends_here && self.selection != self.bar_closed {
                let highlights = self.picked_highlights().len();
                bar = union(&lines).map(|bounds| (bounds, BarTarget::Selection { highlights }));
            }
        }
        PageMarks {
            under_ink,
            over_ink,
            selection,
            bar,
        }
    }

    /// The bitmap of a whole page drawn `page_box` logical pixels big.
    fn page_ink(&self, page: usize, page_box: (f32, f32)) -> Option<Ink<'_>> {
        let place = Bounds::new(
            Point::default(),
            gpui_kit::size(px(page_box.0), px(page_box.1)),
        );
        let picture = &self.pages.get(&page)?.image;
        Some(Ink { picture, place })
    }

    /// A tinted box for each link on a page, and whether it goes over the
    /// ink because a dark fill would hide it. Over a link the pointer is a
    /// hand and a tooltip names where it goes.
    fn link_boxes(
        &self,
        page: usize,
        size: PageSize,
        page_box: (f32, f32),
        cx: &App,
    ) -> Vec<(bool, Stateful<Div>)> {
        let Some(links) = self.links.get(&page) else {
            return Vec::new();
        };
        let theme = cx.theme();
        let (tint, dark) = (theme.link, usize::from(theme.mode.is_dark()));
        let ink = self.page_ink(page, page_box);
        links
            .iter()
            .enumerate()
            .map(|(at, link)| {
                let area = to_box(link.rect, size, page_box);
                let over = is_covered(ink, area);
                let (tint, dark) = if over { (pale(tint), 1) } else { (tint, dark) };
                let (rest, hover) = (LINK_TINT[dark], LINK_TINT_HOVER[dark]);
                // A DOI or arXiv link gets the work's card on click, so no
                // tooltip covers it.
                let label: Option<SharedString> = match &link.target {
                    LinkTarget::Page { page, .. } => {
                        Some(format!("Go to page {}", page + 1).into())
                    }
                    LinkTarget::Uri(uri) if Identifier::parse(uri).is_some() => None,
                    LinkTarget::Uri(uri) => Some(uri.clone().into()),
                };
                let internal = matches!(link.target, LinkTarget::Page { .. });
                let link = div()
                    .id(ElementId::NamedInteger(
                        "link".into(),
                        (page * 10_000 + at) as u64,
                    ))
                    .role(Role::Link)
                    .when_some(label.clone(), |link, label| link.aria_label(label))
                    .absolute()
                    .left(area.origin.x)
                    .top(area.origin.y)
                    .w(area.size.width)
                    .h(area.size.height)
                    .rounded(px(2.))
                    .bg(tint.opacity(rest))
                    .hover(move |link| link.bg(tint.opacity(hover)))
                    .cursor_pointer()
                    .when_some(label, |link, label| {
                        link.tooltip(move |window, cx| {
                            let label = label.clone();
                            Tooltip::element(move |_, cx| {
                                div().flex().gap(metrics::SNUG).child(label.clone()).when(
                                    internal,
                                    |tip| {
                                        tip.child(
                                            div()
                                                .text_color(cx.theme().muted_foreground)
                                                .child(BESIDE_HINT),
                                        )
                                    },
                                )
                            })
                            .build(window, cx)
                        })
                    });
                (over, link)
            })
            .collect()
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
        let device = window.scale_factor();
        let (box_width, box_height) = page_box(size, self.scale(), device);
        let wanted = bitmap_size(box_width, box_height, device);
        let exact = (
            (box_width * device).round() as u32,
            (box_height * device).round() as u32,
        );
        // A page that is not drawn yet renders at once. One drawn at
        // another zoom waits until the zoom stops, and shows stretched.
        let current = self.pages.get(&index).map(|page| page.size);
        if current != Some(wanted)
            && (current.is_none() || self.settled)
            && !self.rendering.contains(&index)
            && self.rendering.len() < MAX_RENDERING
        {
            self.request(index, wanted, Target::Page, cx);
        }
        if let Some(old) = self.parts.remove(&index) {
            if old.page == exact {
                self.parts.insert(index, old);
            } else {
                cx.drop_image(old.image, Some(window));
            }
        }
        if wanted != exact
            && self.settled
            && !self.rendering_parts.contains(&index)
            && let Some(area) = self.wanted_part(index, exact, device)
        {
            self.request(index, exact, Target::Part(area), cx);
        }
        let picture = self.pages.get(&index).map(|page| page.image.clone());
        let part = self
            .parts
            .get(&index)
            .map(|part| (part.area, part.image.clone()));
        let page_box = (box_width, box_height);
        let PageMarks {
            under_ink,
            over_ink,
            selection,
            bar,
        } = self.page_marks(index, size, page_box, self.page_ink(index, page_box), cx);
        // The bar acts on the pane in use, as its keys do.
        let bar = bar.filter(|_| self.pane.active);
        let card = self.page_card(index, &|line| to_box(line, size, page_box), cx);
        // The pointing hand over what a click opens: a card, or the bar of a
        // highlight.
        let citations = match &self.references {
            ReferenceList::Read(references) => references
                .citations
                .iter()
                .filter(|citation| citation.page_index as usize == index)
                .map(|citation| page_rect(&citation.rect))
                .collect(),
            _ => Vec::new(),
        };
        let pointers: Vec<Div> = self
            .printed
            .get(&index)
            .into_iter()
            .flatten()
            .flat_map(|(lines, _)| lines.iter().copied())
            .chain(citations)
            .chain(markup::lines(&self.annotations, index))
            .map(|line| {
                let line = to_box(line, size, page_box);
                div()
                    .absolute()
                    .left(line.origin.x)
                    .top(line.origin.y)
                    .w(line.size.width)
                    .h(line.size.height)
                    .cursor_pointer()
            })
            .collect();
        let (links_over, links): (Vec<_>, Vec<_>) = self
            .link_boxes(index, size, (box_width, box_height), cx)
            .into_iter()
            .partition(|(over, _)| *over);
        let texts = self.live_texts(index, size, page_box, cx);
        let landing = self
            .landing
            .filter(|landing| landing.page == index)
            .map(|landing| landing_mark(landing, box_height / size.height, cx));
        let drawn_box = self.drawn_box(index, size, page_box, cx);
        let page_bounds = self.page_bounds.clone();
        // Moved sideways by whole device pixels, so the bitmap is not
        // resampled.
        let scrolled = (self.scroll_x.get() * device).round() / device;
        let left = self.page_left(box_width) - scrolled;
        let below = if last {
            metrics::PAGE_GAP
        } else {
            Pixels::ZERO
        };
        // The row is as tall as `page_tops` says, and the page is moved
        // into place from the row's top left, so it can be wider than the
        // list.
        div()
            .relative()
            .w_full()
            .h(gap_above(index) + px(box_height) + below)
            .child(
                div()
                    .id(("page", index))
                    .role(Role::Image)
                    .aria_label(format!("Page {}", index + 1))
                    .relative()
                    .top(gap_above(index))
                    .left(px(left))
                    .w(px(box_width))
                    .h(px(box_height))
                    .bg(white())
                    .shadow_sm()
                    .cursor(CursorStyle::IBeam)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |reader, event, window, cx| {
                            reader.mouse_down(index, event, window, cx)
                        }),
                    )
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                page_bounds.borrow_mut().insert(index, bounds);
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    )
                    // Under the bitmap, so the ink stays on top.
                    .children(under_ink)
                    .children(links.into_iter().map(|(_, link)| link))
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, _| paint_page(bounds, picture, part, window),
                        )
                        .absolute()
                        .size_full(),
                    )
                    // Over the bitmap, so a fill in the PDF cannot hide it.
                    .children(over_ink)
                    .children(links_over.into_iter().map(|(_, link)| link))
                    .children(selection)
                    .children(landing)
                    .children(drawn_box)
                    .children(pointers)
                    .children(texts)
                    .when_some(card, |page, (target, card)| {
                        // Below the DOI or citation, so the sentence stays
                        // readable; above it when there is no room below.
                        page.child(
                            div().absolute().top_0().left_0().child(
                                deferred(
                                    anchored()
                                        .position_mode(AnchoredPositionMode::Local)
                                        .attach(target, Anchor::BottomCenter)
                                        .anchor(Anchor::TopCenter)
                                        .offset(point(px(0.), metrics::CARD_OFFSET))
                                        .child(card),
                                )
                                .with_priority(2),
                            ),
                        )
                    })
                    .when_some(bar, |page, (target, kind)| {
                        // Drawn after every page, so the next page does not
                        // cover it. Above the text, or below it at the top
                        // of the window.
                        page.child(
                            div().absolute().top_0().left_0().child(
                                deferred(
                                    anchored()
                                        .position_mode(AnchoredPositionMode::Local)
                                        .attach(target, Anchor::TopCenter)
                                        .anchor(Anchor::BottomCenter)
                                        .offset(point(px(0.), -markup::metrics::BAR_OFFSET))
                                        .child(markup::bar(&kind, cx)),
                                )
                                .with_priority(1),
                            ),
                        )
                    })
                    .test_support(),
            )
            .into_any_element()
    }

    /// Sees each scroll over the pages before the list does: its listener
    /// is added after the list's, and the bubble phase runs the last added
    /// first. Cards and bars drawn over the pages come later still, so they
    /// scroll on their own.
    fn scroll_listener(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let reader = cx.entity().downgrade();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, window, _| {
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble || !hitbox.should_handle_scroll(window) {
                        return;
                    }
                    let used = reader
                        .update(cx, |reader, cx| reader.scroll(event, cx))
                        .unwrap_or(false);
                    if used {
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
    }

    /// Starts the wait for `SETTLE` again when the view changed since the
    /// last frame. When it ends, the pages on screen get their parts, and
    /// pages off screen give theirs back.
    fn watch_view(&mut self, window: &Window, cx: &mut Context<Self>) {
        let view = View {
            top: self.list.logical_scroll_top(),
            x: self.scroll_x.get(),
            scale: self.scale(),
            device: window.scale_factor(),
            bounds: self.list.viewport_bounds(),
        };
        if view == self.view {
            return;
        }
        self.view = view;
        self.settled = false;
        self._settle = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            this.update(cx, |reader, cx| {
                reader.settled = true;
                let shown = reader.pages_on_screen();
                let far: Vec<usize> = reader
                    .parts
                    .keys()
                    .copied()
                    .filter(|page| !shown.contains(page))
                    .collect();
                for page in far {
                    if let Some(old) = reader.parts.remove(&page) {
                        cx.drop_image(old.image, None);
                    }
                }
                cx.notify();
            })
            .ok();
        }));
    }

    /// The pages the view shows a part of, as of the last frame.
    fn pages_on_screen(&self) -> RangeInclusive<usize> {
        let tops = self.page_tops(self.device);
        let top = pan::content_y(&tops, self.list.logical_scroll_top());
        let height = self.view.bounds.size.height;
        pan::page_at(&tops, top)..=pan::page_at(&tops, top + height)
    }

    /// Where each page's row starts in the scrolling content, and at the
    /// end the content's height: the gap above each page (taller above the
    /// first), the page, and the gap under the last page, as `render_page`
    /// lays them out.
    fn page_tops(&self, device: f32) -> Rc<[Pixels]> {
        let State::Open { sizes, .. } = &self.state else {
            return Rc::new([Pixels::ZERO]);
        };
        let scale = self.scale();
        let mut top = Pixels::ZERO;
        let mut tops = vec![top];
        for (page, size) in sizes.iter().enumerate() {
            top += gap_above(page) + px(page_box(*size, scale, device).1);
            tops.push(top);
        }
        if let Some(end) = tops.last_mut().filter(|_| !sizes.is_empty()) {
            *end += metrics::PAGE_GAP;
        }
        tops.into()
    }

    /// The width of the scrolling content: the reader's width, or the widest
    /// page and its margins when the zoom makes that wider.
    fn content_width(&self) -> f32 {
        let State::Open { sizes, .. } = &self.state else {
            return self.width;
        };
        let widest = sizes.iter().map(|size| size.width).fold(0., f32::max);
        (widest * self.scale() + 2. * f32::from(metrics::PAGE_MARGIN)).max(self.width)
    }
}

impl Render for Reader {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = self.pane.width;
        let device = window.scale_factor();
        if (width - self.width).abs() >= 0.5 || device != self.device {
            let resize = |reader: &mut Self| {
                reader.width = width;
                reader.device = device;
            };
            if self.zoom == Zoom::FitWidth && self.width > 0. {
                self.keep_line(resize);
            } else {
                resize(self);
            }
        }
        self.watch_view(window, cx);
        self.close_hidden_text(window, cx);
        // A wider window or a lower zoom leaves less to scroll sideways.
        self.scroll_x
            .set(self.scroll_x.get().min(self.max_scroll_x()));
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
                .key_context(KEY_CONTEXT)
                .track_focus(&self.focus)
                .on_action(cx.listener(|this, _: &SelectAll, window, cx| {
                    if this.focus.is_focused(window) {
                        this.select_all(cx);
                    } else {
                        // The text field in focus selects its own text.
                        window.dispatch_action(Box::new(input::SelectAll), cx);
                    }
                }))
                .on_action(cx.listener(|this, _: &CopySelection, window, cx| {
                    if this.has_selection() {
                        this.copy(cx);
                    } else {
                        // The text field in focus copies its own selection.
                        window.dispatch_action(Box::new(input::Copy), cx);
                    }
                }))
                .on_action(cx.listener(|this, _: &CopyAsLatex, window, cx| {
                    if this.has_selection() {
                        this.copy_latex(window, cx);
                    }
                }))
                .on_action(
                    cx.listener(|this, _: &HighlightSelection, _, cx| this.highlight_selection(cx)),
                )
                .on_action(cx.listener(|this, _: &Find, window, cx| this.focus_search(window, cx)))
                .on_action(cx.listener(|this, _: &GoBack, _, cx| this.go_back(cx)))
                .on_action(cx.listener(|this, _: &GoForward, _, cx| this.go_forward(cx)))
                .on_action(
                    cx.listener(|this, _: &GoToPage, window, cx| this.focus_page_field(window, cx)),
                )
                .on_action(
                    cx.listener(|this, _: &PinBox, window, cx| this.toggle_pinning(window, cx)),
                )
                .on_action(cx.listener(|this, _: &AddTextBox, window, cx| {
                    this.toggle_adding_text(window, cx)
                }))
                .on_action(cx.listener(|this, _: &EditTextBox, window, cx| {
                    if !this.focus.is_focused(window) || !this.edit_text(window, cx) {
                        cx.propagate();
                    }
                }))
                .on_action(cx.listener(|this, _: &FindNext, _, cx| this.find_next(true, cx)))
                .on_action(cx.listener(|this, _: &FindPrevious, _, cx| this.find_next(false, cx)))
                .on_action(cx.listener(|this, _: &RemoveHighlight, window, cx| {
                    if this.focus.is_focused(window) && !this.picked_highlights().is_empty() {
                        this.remove_highlight(window, cx);
                    } else {
                        cx.propagate();
                    }
                }))
                .on_action(cx.listener(|this, _: &Dismiss, window, cx| this.dismiss(window, cx)))
                .child(
                    div()
                        .size_full()
                        .relative()
                        .bg(background)
                        .on_pinch(cx.listener(|this, event: &PinchEvent, _, cx| {
                            this.zoom_at(1. + event.delta, Some(event.position), cx);
                        }))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| this.clear_marks(cx)),
                        )
                        // The side buttons of a mouse, as in a browser.
                        .on_mouse_down(
                            MouseButton::Navigate(NavigationDirection::Back),
                            cx.listener(|this, _, _, cx| this.go_back(cx)),
                        )
                        .on_mouse_down(
                            MouseButton::Navigate(NavigationDirection::Forward),
                            cx.listener(|this, _, _, cx| this.go_forward(cx)),
                        )
                        .on_mouse_move(cx.listener(Self::mouse_move))
                        .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
                        .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
                        .child(
                            list(
                                self.list.clone(),
                                cx.processor(|this, index, window, cx| {
                                    this.render_page(index, window, cx)
                                }),
                            )
                            .size_full(),
                        )
                        .child(self.scroll_listener(cx))
                        .child(Scrollbar::new(&PageScroll {
                            list: self.list.clone(),
                            tops: self.page_tops(device),
                            x: self.scroll_x.clone(),
                            width: px(self.content_width()),
                        })),
                )
                .children(self.pin_canvas(cx))
                .child(self.pin_panels(window, cx))
                .child(self.controls(window, cx))
                .child(self.gesture_listener(cx))
                .into_any_element(),
        };
        div().size_full().bg(background).child(content)
    }
}

/// The reader's scroll bars. GPUI's list counts a page it has not laid out
/// yet as 0 px tall, so its own scrollbar knows only the pages drawn so far,
/// and its thumb is too long and too low. The reader knows every page's
/// height from its size and the zoom, so the thumb comes from those. The
/// horizontal bar shows when the zoom makes the pages wider than the view.
#[derive(Clone)]
struct PageScroll {
    list: ListState,
    /// From `Reader::page_tops`.
    tops: Rc<[Pixels]>,
    /// `Reader::scroll_x`.
    x: Rc<Cell<f32>>,
    /// From `Reader::content_width`.
    width: Pixels,
}

impl PageScroll {
    fn height(&self) -> Pixels {
        self.tops.last().copied().unwrap_or_default()
    }
}

impl ScrollbarHandle for PageScroll {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.list.viewport_bounds()
    }

    fn offset(&self) -> Point<Pixels> {
        let y = pan::content_y(&self.tops, self.list.logical_scroll_top());
        point(px(-self.x.get()), -y)
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        if self.tops.len() < 2 {
            return;
        }
        let view = self.viewport_bounds().size;
        let end = (self.width - view.width).max(Pixels::ZERO);
        self.x.set(f32::from((-offset.x).clamp(Pixels::ZERO, end)));
        let end = (self.height() - view.height).max(Pixels::ZERO);
        let y = (-offset.y).clamp(Pixels::ZERO, end);
        self.list.scroll_to(pan::list_offset(&self.tops, y));
    }

    fn content_size(&self) -> Size<Pixels> {
        size(
            self.width.max(self.viewport_bounds().size.width),
            self.height(),
        )
    }

    fn start_drag(&self) {
        self.list.scrollbar_drag_started();
    }

    fn end_drag(&self) {
        self.list.scrollbar_drag_ended();
    }
}

/// True when `(x, y)` is inside `area`, both in PDF user space.
pub fn contains(area: Rect, x: f32, y: f32) -> bool {
    (area.left..=area.right).contains(&x) && (area.bottom..=area.top).contains(&y)
}

/// The gap above a page in the scrolling content. Above the first page it
/// is a page gap under the reader's controls, so they never cover it.
fn gap_above(page: usize) -> Pixels {
    match page {
        0 => metrics::CONTROLS_CLEARANCE + metrics::PAGE_GAP,
        _ => metrics::PAGE_GAP,
    }
}

/// A page's box on screen in logical pixels: its size in points at `scale`,
/// rounded to whole device pixels.
fn page_box(size: PageSize, scale: f32, device: f32) -> (f32, f32) {
    let whole = |points: f32| (points * scale * device).round().max(1.) / device;
    (whole(size.width), whole(size.height))
}

/// The bitmap for a page box: one pixel per device pixel up to
/// `MAX_PIXELS`. A larger page gets `LARGE_PAGE_PIXELS` in the same shape,
/// under the sharp part on screen.
fn bitmap_size(box_width: f32, box_height: f32, device: f32) -> (u32, u32) {
    let (width, height) = (box_width * device, box_height * device);
    let shrink = if width * height <= MAX_PIXELS {
        1.
    } else {
        (LARGE_PAGE_PIXELS / (width * height)).sqrt()
    };
    (
        (width * shrink).round().max(1.) as u32,
        (height * shrink).round().max(1.) as u32,
    )
}

/// A line in PDF user space as a box in a page drawn `page_box` logical
/// pixels big, from the page's top left.
fn to_box(line: Rect, size: PageSize, page_box: (f32, f32)) -> Bounds<Pixels> {
    let (x, y) = (page_box.0 / size.width, page_box.1 / size.height);
    Bounds::new(
        point(px(line.left * x), px((size.height - line.top) * y)),
        gpui_kit::size(
            px((line.right - line.left) * x),
            px((line.top - line.bottom) * y),
        ),
    )
}

fn page_rect(rect: &PageRect) -> Rect {
    Rect {
        left: rect.x0 as f32,
        bottom: rect.y0 as f32,
        right: rect.x1 as f32,
        top: rect.y1 as f32,
    }
}

/// The box around a selection's or a highlight's lines.
fn union(lines: &[Bounds<Pixels>]) -> Option<Bounds<Pixels>> {
    lines.iter().copied().reduce(|all, line| all.union(&line))
}

/// A bar in the page's left margin beside the line a link landed on. It
/// fades out, so the eye finds the equation or the table, then the page is
/// clean again. `points` is logical pixels per point.
fn landing_mark(landing: Landing, points: f32, cx: &App) -> impl IntoElement {
    let accent = cx.theme().link;
    div()
        .absolute()
        .left(px(LANDING_INSET * points))
        .top(px(landing.y * points))
        .w(metrics::MARK_WIDTH)
        .h(px(LANDING_HEIGHT * points))
        .rounded_full()
        .bg(accent)
        .with_animation(
            ElementId::NamedInteger("landing".into(), landing.count as u64),
            Animation::new(LANDING_MARK).with_easing(ease_in_out),
            // Full strength for most of its time, then gone.
            |mark, delta| mark.opacity(((1. - delta) * 3.).min(1.)),
        )
}

/// Paints the page's bitmap stretched to the page, and the sharp part
/// pixel for pixel on top. The page's bitmap is left out under the part:
/// both are clear where the page has no ink, so ink on ink would draw the
/// edges of the letters twice and make them bolder there.
fn paint_page(
    bounds: Bounds<Pixels>,
    page: Option<Arc<RenderImage>>,
    part: Option<(Area, Arc<RenderImage>)>,
    window: &mut Window,
) {
    fn paint(image: Arc<RenderImage>, at: Bounds<Pixels>, window: &mut Window) {
        if let Err(error) = window.paint_image(at, at, Corners::default(), image, 0, false) {
            eprintln!("paper-app: cannot paint a page: {error}");
        }
    }
    let Some((area, part)) = part else {
        if let Some(page) = page {
            paint(page, bounds, window);
        }
        return;
    };
    // GPUI puts an image's edges on whole device pixels, rounding halves
    // toward zero. The part and the masks around it start from the page's
    // corner rounded the same way, so they meet on the same pixel rows.
    let device = window.scale_factor();
    let snap = |x: Pixels| {
        let x = f32::from(x) * device;
        if (x - x.trunc()).abs() == 0.5 {
            x.trunc()
        } else {
            x.round()
        }
    };
    let (left, top) = (snap(bounds.left()), snap(bounds.top()));
    let (right, bottom) = (snap(bounds.right()), snap(bounds.bottom()));
    let (x0, y0) = (left + area.x as f32, top + area.y as f32);
    let (x1, y1) = (x0 + area.width as f32, y0 + area.height as f32);
    let rect = |l: f32, t: f32, r: f32, b: f32| {
        Bounds::from_corners(
            point(px(l / device), px(t / device)),
            point(px(r / device), px(b / device)),
        )
    };
    if let Some(page) = page {
        let around = [
            rect(left, top, right, y0),
            rect(left, y1, right, bottom),
            rect(left, y0, x0, y1),
            rect(x1, y0, right, y1),
        ];
        for strip in around {
            if strip.size.width > Pixels::ZERO && strip.size.height > Pixels::ZERO {
                window.with_content_mask(Some(ContentMask { bounds: strip }), |window| {
                    paint(page.clone(), bounds, window)
                });
            }
        }
    }
    paint(part, rect(x0, y0, x1, y1), window);
}

/// PDFium draws on transparency so highlights can sit behind the ink.
/// Only adjust coverage inside glyph boxes. Overlapping glyphs must not
/// receive the adjustment twice, and ink outside text keeps its original alpha.
/// The bitmap is the part of the page drawn at `page` pixels whose top
/// left is at `origin`, or all of it.
fn strengthen_ink(
    bitmap: &mut paper_pdf::Bitmap,
    size: PageSize,
    page: (u32, u32),
    origin: (u32, u32),
    chars: &[TextChar],
) {
    if chars.is_empty() {
        return;
    }
    let width = bitmap.width as usize;
    let height = bitmap.height as usize;
    let pixels_per_point = page.0 as f32 / size.width;
    let vertical = page.1 as f32 / size.height;
    // The page's pixels from `from` to `to`, in the bitmap.
    let span = |from: f32, to: f32, origin: u32, end: usize| {
        let at = |x: i64| (x - i64::from(origin)).clamp(0, end as i64) as usize;
        at(from.floor() as i64)..at(to.ceil() as i64)
    };
    let mut mask = vec![false; width * height];
    for rect in chars
        .iter()
        .filter(|c| !c.ch.is_whitespace())
        .filter_map(|c| c.rect)
    {
        let columns = span(
            rect.left * pixels_per_point,
            rect.right * pixels_per_point,
            origin.0,
            width,
        );
        let rows = span(
            (size.height - rect.top) * vertical,
            (size.height - rect.bottom) * vertical,
            origin.1,
            height,
        );
        for row in rows {
            mask[row * width + columns.start..row * width + columns.end].fill(true);
        }
    }
    // A second coat at the same coverage adds a × (1 − a). Fade it out
    // at small sizes, where nearly every pixel of a letter is an edge.
    let strength = (pixels_per_point / 2.5).min(1.);
    let pixels = &mut bitmap.bgra;
    for (index, in_text) in mask.into_iter().enumerate() {
        let i = index * 4;
        let alpha = pixels[i + 3];
        if !in_text || alpha == 0 || alpha == 255 {
            continue;
        }
        let (x, y) = (index % width, index / width);
        let columns = x.saturating_sub(1)..=(x + 1).min(width - 1);
        let mut rows = y.saturating_sub(1)..=(y + 1).min(bitmap.height as usize - 1);
        if rows.any(|row| {
            columns
                .clone()
                .any(|col| pixels[(row * width + col) * 4 + 3] == 0)
        }) {
            let a = f32::from(alpha) / 255.;
            pixels[i + 3] += (strength * a * (255 - alpha) as f32).round() as u8;
        }
    }
}

/// Takes the white out of a page's colors and into their transparency: the
/// page looks the same on the white it is drawn on, and marks under it show
/// through as if multiplied with it. A page filled with white, a scan, or a
/// shaded block would otherwise be opaque and hide them.
fn clear_white(bitmap: &mut paper_pdf::Bitmap) {
    for pixel in bitmap.bgra.as_chunks_mut::<4>().0 {
        if *pixel == [255; 4] {
            *pixel = [0; 4];
            continue;
        }
        let [b, g, r, alpha] = pixel.map(u32::from);
        // No ink, or black ink, which has no white in it.
        if alpha == 0 || b | g | r == 0 {
            continue;
        }
        let on_white = [b, g, r].map(|c| (c * alpha + 127) / 255 + 255 - alpha);
        let white = on_white.into_iter().min().unwrap_or(0);
        let ink = 255 - white;
        for (channel, color) in pixel.iter_mut().zip(on_white) {
            *channel = ((color - white) * 255 + ink / 2)
                .checked_div(ink)
                .unwrap_or(0) as u8;
        }
        pixel[3] = ink as u8;
    }
}

/// A bitmap of a page, or of a part of it, and where it lies on the page in
/// logical pixels.
#[derive(Clone, Copy)]
struct Ink<'a> {
    picture: &'a RenderImage,
    place: Bounds<Pixels>,
}

/// Whether a dark or strongly colored fill lies behind the text in `area`,
/// a box on the page: a mark under it would not show. Looks just above and
/// below the text, because the letters of a bold heading cover more than
/// half of their own box. Only what the bitmap shows counts.
fn is_covered(ink: Option<Ink>, area: Bounds<Pixels>) -> bool {
    const SAMPLES: usize = 24;
    let Some((Ink { picture, place }, bytes)) =
        ink.and_then(|ink| Some((ink, ink.picture.as_bytes(0)?)))
    else {
        return false;
    };
    let size = picture.size(0);
    let (width, height) = (i32::from(size.width), i32::from(size.height));
    let inked = |x: Pixels, y: Pixels| {
        let x = ((x - place.left()) / place.size.width * width as f32).floor() as i32;
        let y = ((y - place.top()) / place.size.height * height as f32).floor() as i32;
        let shown = (0..width).contains(&x) && (0..height).contains(&y);
        shown.then(|| bytes[(y * width + x) as usize * 4 + 3] > 127)
    };
    let room = area.size.height * 0.08;
    let covered: i32 = (0..SAMPLES)
        .map(|at| area.left() + area.size.width * ((at as f32 + 0.5) / SAMPLES as f32))
        .flat_map(|x| [(x, area.top() - room), (x, area.bottom() + room)])
        .filter_map(|(x, y)| inked(x, y))
        .map(|inked| if inked { 1 } else { -1 })
        .sum();
    covered > 0
}

/// A mark's color over a dark fill, light enough to stand out from it in
/// either theme.
fn pale(color: Hsla) -> Hsla {
    Hsla {
        l: color.l.max(0.75),
        ..color
    }
}

/// GPUI keeps images as BGRA in an RGBA buffer, which is PDFium's order.
fn to_image(bitmap: paper_pdf::Bitmap) -> Arc<RenderImage> {
    let buffer = image::RgbaImage::from_raw(bitmap.width, bitmap.height, bitmap.bgra)
        .expect("PDFium returns width × height × 4 bytes");
    Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]))
}

#[cfg(test)]
mod tests {
    use paper_pdf::PageSize;

    use gpui_kit::component::scroll::ScrollbarHandle as _;
    use gpui_kit::{ListAlignment, ListState, point, px};

    use super::{LARGE_PAGE_PIXELS, PageScroll, bitmap_size, page_box};

    #[test]
    fn reader_strengthens_colored_text_once_and_leaves_graphics_alone() {
        use paper_pdf::{Rect, TextChar};
        let clear = [0, 0, 0, 0];
        let ink = [0, 0, 0, 128];
        let solid = [0, 0, 0, 255];
        let blue = [255, 0, 0, 128];
        let mut bitmap = paper_pdf::Bitmap {
            width: 4,
            height: 2,
            bgra: [ink, solid, blue, clear, ink, ink, solid, blue].concat(),
            renderer: paper_pdf::Renderer::Pdfium,
        };
        let glyph = TextChar {
            ch: 'x',
            rect: Some(Rect {
                left: 0.,
                right: 1.,
                bottom: 0.5,
                top: 1.,
            }),
        };
        super::strengthen_ink(
            &mut bitmap,
            PageSize {
                width: 1.,
                height: 1.,
            },
            (4, 2),
            (0, 0),
            &[glyph, glyph],
        );
        assert_eq!(
            bitmap.bgra,
            [ink, solid, [255, 0, 0, 192], clear, ink, ink, solid, blue].concat()
        );
    }

    /// A bitmap with one color on each row.
    fn bitmap(width: u32, rows: &[[u8; 4]]) -> paper_pdf::Bitmap {
        paper_pdf::Bitmap {
            width,
            height: rows.len() as u32,
            bgra: rows
                .iter()
                .flat_map(|pixel| pixel.repeat(width as usize))
                .collect(),
            renderer: paper_pdf::Renderer::Pdfium,
        }
    }

    /// Marks under the page show through its white, and the page looks as
    /// it did on the white it is drawn on.
    #[test]
    fn a_filled_page_lets_marks_through_and_looks_the_same() {
        let colors = [
            [255, 255, 255, 255],
            [255, 255, 255, 90],
            [0, 0, 0, 255],
            [0, 0, 0, 128],
            [128, 128, 128, 255],
            [227, 246, 253, 255],
            [44, 30, 200, 160],
        ];
        let mut page = bitmap(1, &colors);
        super::clear_white(&mut page);
        let pixels = page.bgra.as_chunks::<4>().0;
        let over = |pixel: &[u8; 4], channel: usize, under: f32| {
            let alpha = f32::from(pixel[3]) / 255.;
            f32::from(pixel[channel]) * alpha + under * (1. - alpha)
        };
        for (old, new) in colors.iter().zip(pixels) {
            for channel in 0..3 {
                let (old, new) = (over(old, channel, 255.), over(new, channel, 255.));
                assert!((old - new).abs() <= 1., "{old} became {new}");
            }
        }
        // On a mark of level 100, white shows the mark, black stays black,
        // and gray darkens it by half.
        for (at, seen) in [(0, 100.), (1, 100.), (2, 0.), (4, 50.)] {
            assert!((over(&pixels[at], 0, 100.) - seen).abs() <= 1., "at {at}");
        }
    }

    /// Marks go over the ink only on a dark fill. Black letters that fill
    /// a heading's box do not count as one.
    #[test]
    fn only_a_dark_fill_covers_a_mark() {
        let (white, black, blue) = ([255; 4], [0, 0, 0, 255], [61, 33, 20, 255]);
        let covered = |rows: [[u8; 4]; 5]| {
            let mut page = bitmap(10, &rows.map(|row| [row; 4]).concat());
            super::clear_white(&mut page);
            // The middle fifth of the page is the line.
            let line = super::Bounds::new(point(px(2.), px(8.)), super::size(px(6.), px(4.)));
            let picture = &super::to_image(page);
            // The bitmap shows the page from `x` on.
            let from = |x: f32| {
                let place = super::Bounds::new(point(px(x), px(0.)), super::size(px(10.), px(20.)));
                super::is_covered(Some(super::Ink { picture, place }), line)
            };
            // A bitmap of a part of the page finds the same fill, also when
            // the line begins outside it.
            assert_eq!(from(0.), from(6.));
            from(0.)
        };
        assert!(!covered([white; 5]));
        assert!(!covered([white, white, black, white, white]));
        assert!(covered([blue, blue, blue, blue, blue]));
        assert!(covered([blue, blue, white, blue, blue]));
    }

    /// A part of a page gets the ink the whole page gets at the same
    /// pixels, so the sharp part on screen has the weight of the page.
    #[test]
    fn a_part_of_a_page_is_strengthened_as_the_whole_page() {
        use paper_pdf::{Rect, TextChar};
        let (width, height) = (12u32, 8u32);
        // Ink of every coverage, with clear pixels between, so the edge
        // rule touches many of them.
        let alpha = |x: u32, y: u32| {
            if (x + y).is_multiple_of(3) {
                0
            } else {
                (x * 20 + y * 7) as u8
            }
        };
        let page = |x0: u32, y0: u32, w: u32, h: u32| paper_pdf::Bitmap {
            width: w,
            height: h,
            bgra: (y0..y0 + h)
                .flat_map(|y| (x0..x0 + w).flat_map(move |x| [0, 0, 0, alpha(x, y)]))
                .collect(),
            renderer: paper_pdf::Renderer::Pdfium,
        };
        // 1 pt is 2 px; the glyph covers columns 2 to 9 and rows 2 to 5.
        let size = PageSize {
            width: 6.,
            height: 4.,
        };
        let glyph = TextChar {
            ch: 'x',
            rect: Some(Rect {
                left: 1.,
                right: 4.5,
                bottom: 1.,
                top: 3.,
            }),
        };
        let mut whole = page(0, 0, width, height);
        super::strengthen_ink(&mut whole, size, (width, height), (0, 0), &[glyph]);
        let (x0, y0, w, h) = (5, 3, 6, 4);
        let mut part = page(x0, y0, w, h);
        super::strengthen_ink(&mut part, size, (width, height), (x0, y0), &[glyph]);
        // Pixels on the part's edge have neighbors the part cannot see.
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let at = |bitmap: &paper_pdf::Bitmap, x: u32, y: u32| {
                    bitmap.bgra[((y * bitmap.width + x) * 4 + 3) as usize]
                };
                assert_eq!(at(&part, x, y), at(&whole, x0 + x, y0 + y), "at {x}, {y}");
            }
        }
        assert_ne!(whole.bgra, page(0, 0, width, height).bgra);
    }

    /// The thumb's offset and the page under it map both ways, also over
    /// pages of different heights that the list has not laid out.
    #[test]
    fn the_scrollbar_finds_the_page_under_its_offset() {
        let scroll = PageScroll {
            list: ListState::new(3, ListAlignment::Top, px(800.)),
            // Rows of 100, 200, and 50 px.
            tops: [px(0.), px(100.), px(300.), px(350.)].into(),
            x: Default::default(),
            width: px(0.),
        };
        for (y, page, in_page) in [(0., 0, 0.), (99., 0, 99.), (100., 1, 0.), (250., 1, 150.)] {
            scroll.set_offset(point(px(0.), px(-y)));
            let top = scroll.list.logical_scroll_top();
            assert_eq!(
                (top.item_ix, top.offset_in_item),
                (page, px(in_page)),
                "at {y}"
            );
            assert_eq!(scroll.offset().y, px(-y));
        }
        // Past the end, the last page's row.
        scroll.set_offset(point(px(0.), px(-500.)));
        assert_eq!(scroll.list.logical_scroll_top().item_ix, 2);
    }

    #[test]
    fn pages_map_onto_whole_device_pixels() {
        let letter = PageSize {
            width: 612.,
            height: 792.,
        };
        // 612 × 1.37 × 2 = 1676.88 device pixels, so the box is 1677 / 2.
        let (width, height) = page_box(letter, 1.37, 2.);
        assert_eq!((width, height), (838.5, 1085.));
        assert_eq!(bitmap_size(width, height, 2.), (1677, 2170));
    }

    /// A letter page at 5 device pixels per point is the largest page that
    /// stays one exact bitmap; past it the bitmap halves, and the part on
    /// screen is drawn sharp instead.
    #[test]
    fn a_page_past_the_limit_gets_a_smaller_bitmap() {
        assert_eq!(bitmap_size(1530., 1980., 2.), (3060, 3960));
        let (width, height) = bitmap_size(1531., 1981.5, 2.);
        assert!((width * height) as f32 <= LARGE_PAGE_PIXELS * 1.001);
        assert!((width * height) as f32 >= LARGE_PAGE_PIXELS * 0.999);
    }

    #[test]
    fn a_huge_page_keeps_its_shape_under_the_pixel_cap() {
        let (width, height) = bitmap_size(4000., 1000., 2.);
        assert!((width * height) as f32 <= LARGE_PAGE_PIXELS * 1.001);
        assert!(
            (width as f32 / height as f32 - 4.).abs() < 0.01,
            "{width} × {height}"
        );
    }
}
