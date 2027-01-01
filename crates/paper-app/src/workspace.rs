//! The main window, in three columns that each run the full height: the
//! sidebar, the content with its tabs on top, and the inspector. There is no
//! title bar; the top row of each column moves the window.
//!
//! The Library tab is always open and shows the paper cards; the sidebar
//! lists the library's scopes and the inspector the selected paper. A reader
//! tab shows a PDF; its sidebar switches between the PDF's pages, its
//! contents, highlights, notes, references, and details. Both side panels
//! can be hidden. A reader tab can show two PDFs side by side (see `panes.rs`).

mod panes;
mod presentation;
#[cfg(target_os = "macos")]
pub mod quick_look;

pub use panes::OpenIn;
use panes::{ReaderTab, tab_title};

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::base::actions::{SelectDown, SelectLeft, SelectRight, SelectUp};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{Icon, Selectable as _, Sizable as _, TitleBar, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use paper_engine::{
    Annotation, AnnotationKind, CitationStyle, CollectionNode, Engine, ExportedPdf, Identification,
    ItemDetail, ItemKind, ItemQuery, ItemRow, LookupStatus, MetadataPatch, PaperError, PdfStatus,
    ReaderTabs, Scope, SortColumn, Tag, WindowState,
};
use paper_pdf::Pdf;

use crate::add_doi::{AddDoi, AddDoiEvent};
use crate::cards::{self, layout};
use crate::events::{ChannelObserver, EngineEvent};
use crate::notes::NoteEditor;
use crate::open_files::is_pdf;
use crate::palette::{
    COMMAND_PREFIX, CommandPalette, Membership, PaletteContext, PaletteEvent, plain,
};
use crate::previews::Previews;
use crate::progress::{PaperToast, PdfSearch, Toast, ToastAction, Tone};
use crate::reader::{
    AddTextBox, FindNext, FindPrevious, GoBack, GoForward, GoToPage, PinBox, Reader, Revision,
    Source,
};
use crate::sidebar_menu::{self, SidebarCommand};
use crate::theme::{TypeScale as _, metrics};
use crate::update::{self, CheckResult};
use crate::window_frame;
use crate::works::OpenItem;
use crate::{
    AddByDoi, AddDoiToPaper, AttachPdf, ChooseBeside, CloseTab, CopyBibtex, CopyDoi, DeletePaper,
    EditPaper, ExportPdf, Find, FindPdf, FitWidth, ImportPdfs, KeepAsDocument, MergeDuplicates,
    NewCollection, NewPaper, NextTab, OpenPdf, OpenSelected, PreviousTab, RenamePaper, RetryLookup,
    RevealPdf, ShowCommands, TagWithTopics, ToggleCommandPalette, ToggleFavorite, ToggleFullScreen,
    ToggleLeftPanel, ToggleNotePreview, ToggleRead, ToggleRightPanel, ZoomIn, ZoomOut,
};

/// The key context while the library's papers have the keyboard, and not a
/// text field, a menu, or a dialog.
pub const LIBRARY_CONTEXT: &str = "Library";

/// What a reader tab's sidebar shows.
#[derive(Action, Clone, Copy, Debug, PartialEq, Eq)]
#[action(namespace = paper, no_json)]
pub(crate) enum ReaderPanel {
    Pages,
    Contents,
    Highlights,
    Notes,
    References,
    Details,
}

impl ReaderPanel {
    pub(crate) const ALL: [Self; 6] = [
        Self::Pages,
        Self::Contents,
        Self::Highlights,
        Self::Notes,
        Self::References,
        Self::Details,
    ];

    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::Pages => "Pages",
            Self::Contents => "Contents",
            Self::Highlights => "Annotations",
            Self::Notes => "Notes",
            Self::References => "References",
            Self::Details => "Details",
        }
    }

    fn icon(self) -> Lucide {
        match self {
            Self::Pages => Lucide::GalleryVertical,
            Self::Contents => Lucide::TableOfContents,
            Self::Highlights => Lucide::Highlighter,
            Self::Notes => Lucide::StickyNote,
            Self::References => Lucide::Quote,
            Self::Details => Lucide::Info,
        }
    }

    /// Whether the view scrolls in the sidebar. One that does not fills the
    /// height under the label and scrolls itself.
    fn scrolls(self) -> bool {
        match self {
            Self::Contents | Self::Highlights | Self::References => true,
            Self::Pages | Self::Notes | Self::Details => false,
        }
    }

    /// The view a PDF shows for this choice: Pages in place of Contents when
    /// it has no table of contents. The choice itself stays for other PDFs.
    fn shown(self, lacks_outline: bool) -> Self {
        if self == Self::Contents && lacks_outline {
            Self::Pages
        } else {
            self
        }
    }
}

/// How the Library tab shows its papers.
#[derive(Clone, Copy, PartialEq, Eq)]
enum LibraryView {
    /// Cards with the paper's first figure, in justified rows.
    Grid,
    /// One line per paper.
    List,
}

/// A side panel's edge, which a drag moves to resize the panel. It is also
/// the drag's value, and its view under the pointer, which shows nothing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PanelEdge {
    Sidebar,
    Inspector,
}

impl Render for PanelEdge {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// A paper dragged from the library onto a collection in the sidebar, or
/// from its tab onto the pages of the tab in front. It is also the drag's
/// view: a pill with the paper's title beside the pointer.
#[derive(Clone)]
struct DraggedPaper {
    id: String,
    title: SharedString,
    /// Where the pointer pressed the card, from the card's corner. GPUI
    /// draws the view from there, so the pill moves by it to the pointer.
    grab: Point<Pixels>,
}

impl DraggedPaper {
    fn of(item: &ItemRow) -> Self {
        Self {
            id: item.id.clone(),
            title: item.title.clone().into(),
            grab: Point::default(),
        }
    }

    /// The drag's view, made when the drag starts.
    fn view(&self, grab: Point<Pixels>, _: &mut Window, cx: &mut App) -> Entity<Self> {
        cx.new(|_| Self {
            grab,
            ..self.clone()
        })
    }
}

impl Render for DraggedPaper {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .pl(self.grab.x + metrics::DRAG_PILL_OFFSET.x)
            .pt(self.grab.y + metrics::DRAG_PILL_OFFSET.y)
            .child(
                div()
                    .max_w(metrics::DRAG_PILL_MAX_WIDTH)
                    .h(metrics::SIDEBAR_ROW_HEIGHT)
                    .px(metrics::GAP)
                    .flex()
                    .items_center()
                    .gap(metrics::GAP)
                    .rounded(metrics::RADIUS)
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.popover)
                    .shadow_md()
                    .text_small()
                    .text_color(theme.popover_foreground)
                    .child(
                        Icon::new(Lucide::FileText)
                            .size(metrics::ICON_SIZE)
                            .text_color(theme.muted_foreground),
                    )
                    .child(div().min_w_0().truncate().child(self.title.clone())),
            )
    }
}

/// What a name field in the sidebar names.
#[derive(Clone, PartialEq)]
enum Naming {
    /// A new collection, in `parent` or at the top.
    NewCollection { parent: Option<String> },
    /// The collection or tag whose row the field takes the place of.
    Rename(Scope),
}

/// A name field in the sidebar, in place of a row or where a new collection
/// will show.
struct NameField {
    naming: Naming,
    input: Entity<InputState>,
    _events: Subscription,
}

/// The field over the sidebar's tags. Only the tags whose names hold its text
/// show.
struct TagFilter {
    input: Entity<InputState>,
    _events: Subscription,
}

/// The side panels as the settings keep them: the sidebar, then the inspector.
#[derive(Clone, Copy, PartialEq)]
struct Panels {
    widths: (Pixels, Pixels),
    open: (bool, bool),
}

/// From where a panel ends to the middle of its one-pixel border.
const EDGE_CENTER: Pixels = px(0.5);

/// A panel's width from the settings, or `default` when none is saved. A
/// width out of the panel's range, such as one the old app saved, moves
/// into it.
fn saved_width(saved: Option<f64>, default: Pixels, min: Pixels, max: Pixels) -> Pixels {
    saved.map_or(default, |width| {
        px((width as f32).clamp(f32::from(min), f32::from(max)))
    })
}

/// The Library rows of the sidebar, with their label and icon. All Papers
/// always shows; each other row shows while it has papers.
const LIBRARY_SCOPES: [(&str, Lucide, Scope); 6] = [
    ("All Papers", Lucide::LibraryBig, Scope::All),
    ("Unread", Lucide::CircleDot, Scope::Unread),
    ("Recently Added", Lucide::Clock, Scope::RecentlyAdded),
    ("Documents", Lucide::FilePen, Scope::Documents),
    ("No PDF", Lucide::FileX, Scope::NoPdf),
    (
        "Needs Metadata",
        Lucide::TriangleAlert,
        Scope::NeedsMetadata,
    ),
];

/// The sort menu's columns, in its order.
const SORT_COLUMNS: [(&str, SortColumn); 5] = [
    ("Date Added", SortColumn::Added),
    ("Title", SortColumn::Title),
    ("First Author", SortColumn::FirstAuthor),
    ("Journal", SortColumn::Journal),
    ("Year", SortColumn::Year),
];

pub struct Workspace {
    engine: Arc<Engine>,
    pdf: Option<Pdf>,
    previews: Entity<Previews>,
    /// What the library shows: the sidebar's scope and the search text.
    query: ItemQuery,
    items: Vec<ItemRow>,
    /// The papers in each of `LIBRARY_SCOPES`, for the sidebar.
    scope_counts: [usize; LIBRARY_SCOPES.len()],
    /// Items that hold the same PDF, oldest first in each group.
    duplicates: Vec<Vec<String>>,
    collections: Vec<CollectionNode>,
    tags: Vec<Tag>,
    view: LibraryView,
    /// The list view's scroll position.
    list_scroll: UniformListScrollHandle,
    /// The name field of a collection the user adds, or of the collection
    /// or tag the user renames.
    name_field: Option<NameField>,
    /// The field that filters the sidebar's tags by name, while it shows.
    tag_filter: Option<TagFilter>,
    /// The grid view's columns and the width of its cards.
    grid: layout::Grid,
    /// The center width the grid was made for.
    rows_width: f32,
    list_state: ListState,
    selected: Option<usize>,
    /// The open reader tabs, in tab order.
    tabs: Vec<ReaderTab>,
    /// Original paths are local to this session, never synced with the library.
    live_files: HashMap<String, (PathBuf, Task<()>)>,
    /// The reader tab in front, or `None` for the library.
    front: Option<usize>,
    presentation: Option<presentation::Presentation>,
    #[cfg(target_os = "macos")]
    quick_look: Option<quick_look::Panel>,
    /// Put the keyboard in the pane in use on the next frame.
    focus_pane: bool,
    platform: Rc<dyn Platform>,
    left_open: bool,
    /// Whether the Library tab shows the inspector. A reader tab has none.
    right_open: bool,
    /// The side panels' widths. A drag on a panel's edge changes them, and
    /// the end of the drag saves them (`save_panels`).
    sidebar_width: Pixels,
    inspector_width: Pixels,
    /// The panels as the settings file has them now.
    saved_panels: Panels,
    reader_panel: ReaderPanel,
    /// The notes of the open papers, made when the Notes view first shows
    /// one and dropped with its tab.
    notes: Vec<Entity<NoteEditor>>,
    /// Whether the Notes view shows the note rendered, for every PDF.
    note_preview: bool,
    /// The reader whose Pages strip the sidebar showed in the last frame. A
    /// strip that leaves the screen gives back its bitmaps.
    strip: Option<WeakEntity<Reader>>,
    focus: FocusHandle,
    /// The inspector's paper, favorite state, and library annotation summary,
    /// read once per paper and engine change instead of on each frame.
    detail: Option<(ItemDetail, bool, Vec<Annotation>)>,
    /// The engine counts the pages of new PDFs now, and whether the library
    /// changed since it began, so it looks once more when it ends.
    /// The paper to open next and the page (0 based) its reader starts at,
    /// in place of the page it was left at.
    landing: Option<(String, usize)>,
    counting_pages: bool,
    recount_pages: bool,
    abstract_expanded: bool,
    /// The open command palette, and what had focus before it opened.
    palette: Option<(Entity<CommandPalette>, Option<FocusHandle>, Subscription)>,
    /// The open Add Paper by DOI popup, and what had focus before it opened.
    add_doi: Option<(Entity<AddDoi>, Option<FocusHandle>, Subscription)>,
    /// Scroll the library to the selected card on the next frame.
    reveal_selected: bool,
    /// Each paper's progress toast while it shows.
    toasts: HashMap<String, Entity<PaperToast>>,
    /// The PDF searches since launch that have not found a PDF yet.
    pdf_searches: HashMap<String, PdfSearch>,
    /// The papers whose lookup runs now, and of those the ones the user
    /// asked to look up again.
    looking_up: HashSet<String>,
    retrying: HashSet<String>,
    /// The window's frame now, kept here because the window is gone by the
    /// time closing it saves.
    window_frame: Option<WindowState>,
    _save_on_quit: Subscription,
    #[cfg(feature = "bench")]
    bench: Option<crate::bench::Bench>,
    _events: Task<()>,
}

impl Workspace {
    pub fn new(
        engine: Arc<Engine>,
        pdf: Option<Pdf>,
        launch: crate::Launch,
        platform: Rc<dyn Platform>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.observe_window_bounds(window, |this, window, cx| {
            this.track_window_frame(window, cx);
            this.presentation_bounds_changed(window, cx);
        })
        .detach();
        cx.observe_window_display(window, |this, window, cx| {
            this.track_window_frame(window, cx)
        })
        .detach();
        let (sender, receiver) = async_channel::unbounded();
        engine.set_observer(Arc::new(ChannelObserver(sender)));
        let events = cx.spawn_in(window, async move |this, cx| {
            while let Ok(first) = receiver.recv().await {
                let mut events = vec![first];
                while let Ok(event) = receiver.try_recv() {
                    events.push(event);
                }
                if this
                    .update_in(cx, |this, window, cx| {
                        this.reload(&events);
                        if events.contains(&EngineEvent::Items) {
                            this.count_scopes();
                            this.count_pages(cx);
                            this.retitle_tabs(cx);
                            for note in &this.notes {
                                note.update(cx, |note, _| note.library_changed());
                            }
                            this.close_stale_toasts(window, cx);
                        }
                        for event in &events {
                            this.follow_progress(event, window, cx);
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        // PDFs from the command line, Finder, or the Dock open in tabs, and
        // the window comes to the front for them.
        let opened = launch.opened;
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(first) = opened.recv().await {
                let mut paths = vec![first];
                while let Ok(path) = opened.try_recv() {
                    paths.push(path);
                }
                let shown = this.update_in(cx, |this, window, cx| {
                    window.activate_window();
                    this.open_pdfs(paths, window, cx);
                });
                if shown.is_err() {
                    break;
                }
            }
        })
        .detach();
        if let Some(path) = launch.capture {
            capture_after_first_frames(path, window, cx);
        }
        #[cfg(feature = "bench")]
        let bench = launch
            .bench
            .map(|options| crate::bench::Bench::start(options, launch.started, cx));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let previews = cx.new(|_| Previews::new(engine.clone(), pdf.clone()));
        cx.observe(&previews, |_, _, cx| cx.notify()).detach();
        let works = crate::works::works(cx);
        cx.observe(&works, |_, _, cx| cx.notify()).detach();
        cx.subscribe_in(&works, window, |this, _, event: &OpenItem, window, cx| {
            this.close_add_doi(window, cx);
            this.show_item(&event.0, cx)
        })
        .detach();
        let updater = update::updater(cx);
        cx.observe(&updater, |_, _, cx| cx.notify()).detach();
        cx.subscribe_in(
            &updater,
            window,
            |_, _, result: &CheckResult, window, cx| {
                // A check from Settings shows its result there.
                if window.is_window_active() {
                    window.push_notification(result.notification(), cx);
                }
            },
        )
        .detach();
        let saved = engine.settings();
        let sidebar_width = saved_width(
            saved.sidebar_width,
            metrics::SIDEBAR_WIDTH,
            metrics::SIDEBAR_MIN_WIDTH,
            metrics::SIDEBAR_MAX_WIDTH,
        );
        let inspector_width = saved_width(
            saved.detail_width,
            metrics::INSPECTOR_WIDTH,
            metrics::INSPECTOR_MIN_WIDTH,
            metrics::INSPECTOR_MAX_WIDTH,
        );
        let mut workspace = Self {
            engine,
            pdf,
            previews,
            query: ItemQuery::default(),
            items: Vec::new(),
            scope_counts: [0; LIBRARY_SCOPES.len()],
            duplicates: Vec::new(),
            collections: Vec::new(),
            tags: Vec::new(),
            view: LibraryView::Grid,
            list_scroll: UniformListScrollHandle::new(),
            name_field: None,
            tag_filter: None,
            grid: layout::Grid::new(
                0.,
                metrics::SHEET_MIN_WIDTH,
                metrics::SHEET_MAX_WIDTH,
                metrics::CARD_GAP,
            ),
            rows_width: 0.,
            list_state: ListState::new(0, ListAlignment::Top, px(400.)),
            selected: Some(0),
            tabs: Vec::new(),
            live_files: HashMap::new(),
            front: None,
            presentation: None,
            #[cfg(target_os = "macos")]
            quick_look: quick_look::Panel::new(window),
            focus_pane: false,
            platform,
            left_open: !saved.sidebar_collapsed,
            right_open: !saved.detail_collapsed,
            sidebar_width,
            inspector_width,
            saved_panels: Panels {
                widths: (sidebar_width, inspector_width),
                open: (!saved.sidebar_collapsed, !saved.detail_collapsed),
            },
            reader_panel: ReaderPanel::Contents,
            notes: Vec::new(),
            note_preview: false,
            strip: None,
            focus,
            detail: None,
            landing: None,
            counting_pages: false,
            recount_pages: false,
            abstract_expanded: false,
            palette: None,
            add_doi: None,
            reveal_selected: false,
            toasts: HashMap::new(),
            pdf_searches: HashMap::new(),
            looking_up: HashSet::new(),
            retrying: HashSet::new(),
            window_frame: window_frame::current(window, cx),
            // Quitting closes no tab, so the front reader's page is saved
            // here too.
            _save_on_quit: cx.on_app_quit(|this: &mut Self, cx| {
                this.save_reading_position(cx);
                this.save_notes(cx);
                for reader in this.readers() {
                    reader.update(cx, |reader, _| reader.finish_text());
                }
                this.save_layout(cx);
                #[cfg(target_os = "macos")]
                this.quick_look
                    .iter()
                    .for_each(quick_look::Panel::remove_copy);
                async {}
            }),
            #[cfg(feature = "bench")]
            bench,
            _events: events,
        };
        workspace.reload(&[
            EngineEvent::Items,
            EngineEvent::Collections,
            EngineEvent::Tags,
        ]);
        workspace.count_scopes();
        workspace.count_pages(cx);
        #[cfg(target_os = "macos")]
        cx.observe_self(Self::sync_quick_look).detach();
        // Closing the window drops the workspace before the app quits.
        cx.on_release(|this, cx| this.save_layout(cx)).detach();
        // Drafts compiled while Paper was closed or in the background show
        // their latest build.
        workspace.refresh_documents(cx);
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.refresh_documents(cx);
            }
        })
        .detach();
        workspace
    }

    /// Gives each tab its paper's title as it is now, such as after the
    /// user renamed a document that is open.
    fn retitle_tabs(&self, cx: &mut App) {
        for reader in self.readers() {
            let id = reader.read(cx).item_id.clone();
            let Ok(detail) = self.engine.item_detail(&id) else {
                continue;
            };
            reader.update(cx, |reader, cx| {
                if reader.title != detail.fields.title {
                    reader.title = detail.fields.title.into();
                    cx.notify();
                }
            });
        }
    }

    /// Counts the papers of each Library row. Collections and tags come
    /// with their counts. Only an engine change moves a count, so a new
    /// scope, search, or sort does not count again.
    fn count_scopes(&mut self) {
        for (count, (_, _, scope)) in self.scope_counts.iter_mut().zip(LIBRARY_SCOPES) {
            let query = ItemQuery {
                scope,
                ..ItemQuery::default()
            };
            *count = self
                .engine
                .list_items(&query)
                .map_or(0, |items| items.len());
        }
        self.duplicates = self.engine.duplicate_groups().unwrap_or_default();
    }

    /// Has the engine count the pages of the PDFs it has not counted yet,
    /// such as one just added, so their cards can say how long they are.
    /// The rows that got a count come back as changed items.
    fn count_pages(&mut self, cx: &mut Context<Self>) {
        if self.counting_pages {
            self.recount_pages = true;
            return;
        }
        self.counting_pages = true;
        let engine = self.engine.clone();
        cx.spawn(async move |this, cx| {
            let counted = cx
                .background_executor()
                .spawn(async move { engine.count_pages().await })
                .await;
            if let Err(error) = counted {
                eprintln!("paper-app: cannot count the pages of the PDFs: {error}");
            }
            _ = this.update(cx, |this, cx| {
                this.counting_pages = false;
                if std::mem::take(&mut this.recount_pages) {
                    this.count_pages(cx);
                }
            });
        })
        .detach();
    }

    fn reload(&mut self, events: &[EngineEvent]) {
        if events.contains(&EngineEvent::Items) || events.contains(&EngineEvent::Tags) {
            self.detail = None;
        }
        if events.contains(&EngineEvent::Items) {
            // A change can reorder the list (a new favorite moves to the
            // top), so the selection follows the paper, not its position.
            let selected_id = self
                .selected
                .and_then(|index| self.items.get(index))
                .map(|item| item.id.clone());
            self.items = self.engine.list_items(&self.query).unwrap_or_default();
            self.selected = match selected_id {
                Some(id) => self.items.iter().position(|item| item.id == id),
                None => None,
            }
            .or((!self.items.is_empty()).then_some(0));
            self.rows_width = 0.;
        }
        if events.contains(&EngineEvent::Collections) {
            self.collections = self.engine.collection_tree().unwrap_or_default();
        }
        if events.contains(&EngineEvent::Tags) {
            self.tags = self.engine.tags().unwrap_or_default();
        }
    }

    /// Makes the grid again when the center's width or the papers changed.
    fn layout_rows(&mut self, width: f32) {
        if (width - self.rows_width).abs() < 0.5 {
            return;
        }
        let top = self.list_state.logical_scroll_top();
        let card = top.item_ix * self.grid.columns;
        self.grid = layout::Grid::new(
            width,
            metrics::SHEET_MIN_WIDTH,
            metrics::SHEET_MAX_WIDTH,
            metrics::CARD_GAP,
        );
        self.rows_width = width;
        self.list_state.reset(self.grid.rows(self.items.len()));
        // `reset` forgets the scroll position. Keep the card at the top of
        // the screen at the top.
        self.list_state.scroll_to(ListOffset {
            item_ix: card / self.grid.columns,
            offset_in_item: top.offset_in_item,
        });
    }

    /// Opens the paper's PDF in a reader tab, or brings its tab to the front.
    fn open(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(item) = self.items.get(index).cloned() {
            self.open_item(&item, OpenIn::Tab, cx);
        }
    }

    /// Opens any paper of the library, also one the library does not list now.
    /// A document's copy first takes the latest build of its original.
    fn open_item(&mut self, item: &ItemRow, place: OpenIn, cx: &mut Context<Self>) {
        if self.show_open(&item.id, place, cx) {
            return;
        }
        let (Some(attachment), Some(original)) = (item.pdf_id.clone(), item.pdf_original.clone())
        else {
            return self.open_reader(item, None, place, cx);
        };
        if item.kind != ItemKind::Document {
            return self.open_reader(item, None, place, cx);
        }
        let (engine, item) = (self.engine.clone(), item.clone());
        cx.spawn(async move |this, cx| {
            let id = attachment.clone();
            let refreshed = cx
                .background_executor()
                .spawn(async move { engine.refresh_document(&id).await })
                .await;
            _ = this.update(cx, |this, cx| {
                this.copy_refreshed(&attachment, refreshed, cx);
                this.open_reader(&item, Some(PathBuf::from(original)), place, cx);
            });
        })
        .detach();
    }

    /// Opens the paper's PDF in a new reader. A document's reader, which has
    /// its `original`, follows the original as it is compiled again.
    fn open_reader(
        &mut self,
        item: &ItemRow,
        original: Option<PathBuf>,
        place: OpenIn,
        cx: &mut Context<Self>,
    ) {
        if self.show_open(&item.id, place, cx) {
            return;
        }
        let Some(file) = item
            .pdf_id
            .as_deref()
            .and_then(|id| self.engine.attachment_file(id).ok())
        else {
            return;
        };
        let source = match original {
            Some(original) => {
                let copy = PathBuf::from(&file.path);
                self.watch_document(item.id.clone(), file.id.clone(), copy, original, cx);
                Source::Copy(file.path)
            }
            None => Source::File(file.path),
        };
        let zoom = file.last_zoom.unwrap_or(0.) as f32;
        let start = match self.landing.take_if(|(landing, _)| *landing == item.id) {
            Some((_, page)) => Some((page, zoom)),
            None => file.last_page.map(|page| (page.max(0) as usize, zoom)),
        };
        let (pdf, engine) = (self.pdf.clone(), self.engine.clone());
        let (item_id, title) = (item.id.clone(), SharedString::from(item.title.clone()));
        let reader =
            cx.new(|cx| Reader::new(pdf, engine, item_id, file.id, title, source, start, cx));
        self.place_reader(reader, place, cx);
    }

    /// Opens a library item from a card: its PDF in a tab, or the paper
    /// selected in the library. A search or a list that hides it is cleared.
    pub fn show_item(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.items.iter().any(|item| item.id == id) {
            self.query = ItemQuery::default();
            self.show_new_items(cx);
        }
        let Some(index) = self.items.iter().position(|item| item.id == id) else {
            return;
        };
        if self.items[index].has_pdf {
            self.open(index, cx);
        } else {
            self.selected = Some(index);
            self.bring_to_front(None, cx);
        }
        cx.notify();
    }

    /// Opens the paper's PDF at a page (0 based), such as the page of a
    /// highlight.
    pub fn show_item_at(&mut self, id: &str, page: usize, cx: &mut Context<Self>) {
        self.landing = Some((id.to_string(), page));
        self.show_item(id, cx);
        // A PDF that was open already did not take the page as it opened.
        if let Some(reader) = self.front_reader().cloned()
            && reader.read(cx).item_id == id
            && let Some((_, page)) = self.landing.take()
        {
            reader.update(cx, |reader, cx| reader.go_to_page(page, cx));
        }
    }

    fn bring_to_front(&mut self, tab: Option<usize>, cx: &mut Context<Self>) {
        if tab == self.front {
            return;
        }
        self.save_reading_position(cx);
        // The library and other programs then read the note as it shows.
        self.save_notes(cx);
        if let Some(tab) = self.front.and_then(|tab| self.tabs.get_mut(tab)) {
            tab.leaves_front();
        }
        self.front = tab;
        self.publish_tabs(cx);
        cx.notify();
    }

    fn close_tab(&mut self, tab: usize, cx: &mut Context<Self>) {
        if tab >= self.tabs.len() {
            return;
        }
        let was_front = self.front == Some(tab);
        if was_front {
            self.save_reading_position(cx);
        }
        let closed = self.tabs.remove(tab);
        for reader in closed.panes() {
            self.forget_reader(&reader.read(cx).item_id.clone(), cx);
        }
        self.front = match self.front {
            Some(front) if front == tab => {
                tab.checked_sub(1)
                    .or(if self.tabs.is_empty() { None } else { Some(0) })
            }
            Some(front) if front > tab => Some(front - 1),
            front => front,
        };
        self.publish_tabs(cx);
        cx.notify();
    }

    /// Ends what follows the paper's open PDF, once no reader shows it.
    fn forget_reader(&mut self, item_id: &str, cx: &mut Context<Self>) {
        if self.position_of(item_id, cx).is_some() {
            return;
        }
        self.live_files.remove(item_id);
        if let Some(index) = self
            .notes
            .iter()
            .position(|note| note.read(cx).item_id() == item_id)
        {
            self.notes
                .remove(index)
                .update(cx, |note, cx| note.save(cx));
        }
    }

    /// The reader the user reads in: of a split, the pane in use.
    fn front_reader(&self) -> Option<&Entity<Reader>> {
        self.front
            .and_then(|tab| self.tabs.get(tab))
            .map(ReaderTab::active)
    }

    /// Saves the notes with edits that wait for typing to pause.
    fn save_notes(&self, cx: &mut App) {
        for note in &self.notes {
            note.update(cx, |note, cx| note.save(cx));
        }
    }

    /// Saves where the front tab's readers are. The engine keeps quiet
    /// about a page turn, so the paper's card and the inspector take the
    /// new page here.
    fn save_reading_position(&mut self, cx: &App) {
        let Some(tab) = self.front.and_then(|tab| self.tabs.get(tab)) else {
            return;
        };
        let mut saved = Vec::new();
        // The pane in use last, so its place stays when both show one PDF.
        for reader in tab.panes().iter().chain([tab.active()]) {
            let reader = reader.read(cx);
            if reader.page_count() == 0 {
                continue;
            }
            let page = reader.current_page() as i32;
            let zoom = f64::from(reader.saved_zoom());
            match self
                .engine
                .set_reading_position(&reader.attachment_id, page, zoom)
            {
                Ok(()) => saved.push((reader.attachment_id.clone(), page)),
                Err(error) => {
                    eprintln!("paper-app: cannot save the reading position: {error}")
                }
            }
        }
        for (attachment, page) in saved {
            let read = |item: &&mut ItemRow| item.pdf_id.as_deref() == Some(&attachment);
            if let Some(item) = self.items.iter_mut().find(read) {
                item.last_page = Some(page);
            }
        }
        self.detail = None;
    }

    /// Tells programs beside the app, such as the MCP server, what is open.
    fn publish_tabs(&self, cx: &App) {
        let mut ids: Vec<String> = self
            .readers()
            .map(|reader| reader.read(cx).attachment_id.clone())
            .collect();
        // A split of one PDF names it once.
        ids.dedup();
        let front = self
            .front_reader()
            .map(|reader| reader.read(cx).attachment_id.clone());
        let tabs = ReaderTabs {
            attachment_ids: ids,
            front,
        };
        if let Err(error) = self.engine.set_reader_tabs(tabs) {
            eprintln!("paper-app: cannot publish the reader tabs: {error}");
        }
    }

    fn with_front_reader(
        &self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Reader, &mut Context<Reader>),
    ) {
        if let Some(reader) = self.front_reader() {
            reader.update(cx, f);
        }
    }

    fn zoom_in(&mut self, _: &ZoomIn, _: &mut Window, cx: &mut Context<Self>) {
        self.with_front_reader(cx, |reader, cx| reader.zoom_by(metrics::ZOOM_STEP, cx));
    }

    fn zoom_out(&mut self, _: &ZoomOut, _: &mut Window, cx: &mut Context<Self>) {
        self.with_front_reader(cx, |reader, cx| reader.zoom_by(1. / metrics::ZOOM_STEP, cx));
    }

    fn fit_width(&mut self, _: &FitWidth, _: &mut Window, cx: &mut Context<Self>) {
        self.with_front_reader(cx, |reader, cx| reader.fit_width(cx));
    }

    fn close_front_tab(&mut self, _: &CloseTab, window: &mut Window, cx: &mut Context<Self>) {
        // The menu's shortcut comes here also while the panel is in front.
        #[cfg(target_os = "macos")]
        if self.close_quick_look() {
            return;
        }
        match self.front {
            Some(tab) => self.close_front(tab, cx),
            None => window.remove_window(),
        }
    }

    fn open_selected(&mut self, _: &OpenSelected, _: &mut Window, cx: &mut Context<Self>) {
        if let (None, Some(selected)) = (self.front, self.selected) {
            self.open(selected, cx);
        }
    }

    /// Moves the selection with an arrow key: across or down the grid's
    /// cards, or down the list's rows.
    fn move_selection(&mut self, across: isize, down: isize, cx: &mut Context<Self>) {
        let columns = match self.view {
            LibraryView::Grid => self.grid.columns,
            LibraryView::List if across != 0 => return,
            LibraryView::List => 1,
        };
        self.selected = self
            .selected
            .map(|card| layout::step(card, across, down, columns, self.items.len()));
        self.reveal_selected = true;
        cx.notify();
    }

    fn toggle_left_panel(&mut self, _: &ToggleLeftPanel, _: &mut Window, cx: &mut Context<Self>) {
        self.left_open = !self.left_open;
        cx.notify();
    }

    fn toggle_right_panel(&mut self, _: &ToggleRightPanel, _: &mut Window, cx: &mut Context<Self>) {
        // A reader tab has no inspector, so there the shortcut shows the
        // library's.
        self.right_open = self.front.is_some() || !self.right_open;
        self.bring_to_front(None, cx);
        cx.notify();
    }

    /// Whether the inspector shows now: only beside the Library tab.
    fn right_visible(&self) -> bool {
        self.right_open && self.front.is_none()
    }

    /// The width of the content: what the open panels and their borders
    /// leave of the window.
    fn content_width(&self, window: &Window) -> f32 {
        let panels = self.panel_room(PanelEdge::Sidebar) + self.panel_room(PanelEdge::Inspector);
        f32::from(window.viewport_size().width - panels).max(100.)
    }

    /// The width a side panel takes beside the content now: the panel and
    /// the one-pixel border between them, or nothing when it is hidden.
    fn panel_room(&self, edge: PanelEdge) -> Pixels {
        match edge {
            PanelEdge::Sidebar if self.left_open => self.sidebar_width + px(1.),
            PanelEdge::Inspector if self.right_visible() => self.inspector_width + px(1.),
            _ => px(0.),
        }
    }

    /// Moves a panel's edge to the pointer. The panel stays in its range of
    /// widths, and leaves the content at least `content_min_width`.
    fn drag_panel_edge(
        &mut self,
        edge: PanelEdge,
        pointer_x: Pixels,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let window_width = window.viewport_size().width;
        // The pointer is on the border; the panel ends where the border starts.
        let (wanted, other, min, max) = match edge {
            PanelEdge::Sidebar => (
                pointer_x - EDGE_CENTER,
                PanelEdge::Inspector,
                metrics::SIDEBAR_MIN_WIDTH,
                metrics::SIDEBAR_MAX_WIDTH,
            ),
            PanelEdge::Inspector => (
                window_width - pointer_x - EDGE_CENTER,
                PanelEdge::Sidebar,
                metrics::INSPECTOR_MIN_WIDTH,
                metrics::INSPECTOR_MAX_WIDTH,
            ),
        };
        let room = window_width - self.panel_room(other) - px(1.) - self.content_min_width();
        // The least width wins: in a narrow window the panel keeps it and
        // the content gets less.
        let width = px(f32::from(wanted)
            .min(f32::from(max))
            .min(f32::from(room))
            .max(f32::from(min))
            .round());
        let slot = match edge {
            PanelEdge::Sidebar => &mut self.sidebar_width,
            PanelEdge::Inspector => &mut self.inspector_width,
        };
        if *slot != width {
            *slot = width;
            cx.notify();
        }
    }

    /// Saves which side panels are open at once, and their widths once a drag
    /// on an edge ends, so the window opens with them next time. GPUI ends a
    /// drag and draws the window again on any mouse up, also outside the
    /// window, so the first frame after the drag saves.
    fn save_panels(&mut self, cx: &App) {
        let panels = Panels {
            widths: (self.sidebar_width, self.inspector_width),
            open: (self.left_open, self.right_open),
        };
        if panels == self.saved_panels || cx.has_active_drag() {
            return;
        }
        self.saved_panels = panels;
        let mut settings = self.engine.settings();
        settings.sidebar_width = Some(f32::from(panels.widths.0).into());
        settings.detail_width = Some(f32::from(panels.widths.1).into());
        settings.sidebar_collapsed = !panels.open.0;
        settings.detail_collapsed = !panels.open.1;
        if let Err(error) = self.engine.update_settings(settings) {
            eprintln!("paper-app: cannot save the side panels: {error}");
        }
    }

    fn track_window_frame(&mut self, window: &Window, cx: &App) {
        if let Some(frame) = window_frame::current(window, cx) {
            self.window_frame = Some(frame);
        }
    }

    /// Saves the panels and the window's frame when the window closes or the
    /// app quits.
    fn save_layout(&mut self, cx: &App) {
        self.save_panels(cx);
        let mut settings = self.engine.settings();
        if self.window_frame.is_none() || settings.window == self.window_frame {
            return;
        }
        settings.window = self.window_frame.clone();
        if let Err(error) = self.engine.update_settings(settings) {
            eprintln!("paper-app: cannot save the window's frame: {error}");
        }
    }

    /// The area over a panel's border that a drag resizes the panel from.
    /// It starts under the top row, which moves the window.
    fn panel_edge(&self, edge: PanelEdge, cx: &mut Context<Self>) -> impl IntoElement {
        let (id, width) = match edge {
            PanelEdge::Sidebar => ("sidebar-edge", self.sidebar_width),
            PanelEdge::Inspector => ("inspector-edge", self.inspector_width),
        };
        // Centered on the border, which starts where the panel ends.
        let inset = width + EDGE_CENTER - metrics::PANEL_EDGE_HIT_WIDTH / 2.;
        div()
            .id(id)
            .absolute()
            .top(metrics::TITLE_BAR_HEIGHT)
            .bottom_0()
            .w(metrics::PANEL_EDGE_HIT_WIDTH)
            .map(|area| match edge {
                PanelEdge::Sidebar => area.left(inset),
                PanelEdge::Inspector => area.right(inset),
            })
            // Over the panel and the content, so neither takes the press.
            .occlude()
            .cursor_col_resize()
            .on_drag(edge, |edge, _, _, cx| cx.new(|_| *edge))
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<PanelEdge>, window, cx| {
                    this.drag_panel_edge(*event.drag(cx), event.event.position.x, window, cx)
                }),
            )
            .test_support()
    }

    /// Opens the command palette, or closes it when it is open.
    pub fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_palette_with("", false, window, cx);
    }

    fn toggle_command_palette(
        &mut self,
        _: &ToggleCommandPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_palette(window, cx);
    }

    /// Find in the reader in front; in the library, the palette finds
    /// papers. An open palette keeps the focus.
    fn find(&mut self, _: &Find, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            return;
        }
        match self.front_reader() {
            Some(reader) => reader.update(cx, |reader, cx| reader.focus_search(window, cx)),
            None => self.toggle_palette(window, cx),
        }
    }

    fn show_commands(&mut self, _: &ShowCommands, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_palette_with(COMMAND_PREFIX, false, window, cx);
    }

    /// Finds a paper to show beside the PDF in front.
    fn choose_beside(&mut self, _: &ChooseBeside, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_palette_with("", self.front.is_some(), window, cx);
    }

    fn toggle_palette_with(
        &mut self,
        query: &str,
        beside: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.palette.is_some() {
            self.close_palette(window, cx);
            return;
        }
        self.close_add_doi(window, cx);
        let return_focus = window.focused(cx);
        let context = PaletteContext {
            reading: self.front.is_some(),
            beside,
            split: self
                .front
                .map(|tab| &self.tabs[tab])
                .filter(|tab| tab.is_split())
                .map(|tab| tab.titles(cx).len()),
            has_tabs: !self.tabs.is_empty(),
            paper: self.target(cx),
            scope: self.query.scope.clone(),
            has_duplicates: !self.duplicates.is_empty(),
        };
        let engine = self.engine.clone();
        let palette = cx.new(|cx| CommandPalette::new(engine, context, query, window, cx));
        let events = cx.subscribe_in(&palette, window, Self::on_palette_event);
        self.palette = Some((palette, return_focus, events));
        cx.notify();
    }

    /// Closes the palette and gives the focus back to the view it came from.
    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, return_focus, _)) = self.palette.take() {
            let focus = return_focus.unwrap_or_else(|| self.focus.clone());
            window.focus(&focus, cx);
            cx.notify();
        }
    }

    fn on_palette_event(
        &mut self,
        _: &Entity<CommandPalette>,
        event: &PaletteEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_palette(window, cx);
        match event {
            PaletteEvent::OpenPaper(item, place) if item.has_pdf => {
                self.open_item(item, *place, cx)
            }
            PaletteEvent::OpenPaper(item, _) => self.reveal(&item.id, cx),
            PaletteEvent::ShowScope(scope) => self.set_scope(scope.clone(), cx),
            PaletteEvent::Change(change) => {
                if let Some(paper) = self.target(cx) {
                    self.change_membership(&paper.id, change, window, cx);
                }
            }
            PaletteEvent::Sidebar(command) => self.run_sidebar_command(command, window, cx),
            PaletteEvent::Run(action) => {
                // After the focus is back, so the action reaches that view.
                let action = action.boxed_clone();
                window.defer(cx, move |window, cx| window.dispatch_action(action, cx));
            }
            PaletteEvent::Dismissed => {}
        }
    }

    /// Opens the Add Paper by DOI popup, or closes it when it is open.
    fn add_by_doi(&mut self, _: &AddByDoi, window: &mut Window, cx: &mut Context<Self>) {
        if self.add_doi.is_some() {
            self.close_add_doi(window, cx);
            return;
        }
        if self.palette.is_some() {
            return;
        }
        let return_focus = window.focused(cx);
        let popup = cx.new(|cx| AddDoi::new(window, cx));
        let events = cx.subscribe_in(&popup, window, Self::on_add_doi_event);
        self.add_doi = Some((popup, return_focus, events));
        cx.notify();
    }

    /// Closes the popup and gives the focus back to the view it came from.
    fn close_add_doi(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, return_focus, _)) = self.add_doi.take() {
            let focus = return_focus.unwrap_or_else(|| self.focus.clone());
            window.focus(&focus, cx);
            cx.notify();
        }
    }

    /// Return in the popup adds the work through the same path as a card's
    /// Add to Library. Once the lookup ends, the library selects the paper,
    /// unless the user went on to read a PDF.
    fn on_add_doi_event(
        &mut self,
        _: &Entity<AddDoi>,
        event: &AddDoiEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_add_doi(window, cx);
        let AddDoiEvent::Add(identifier) = event else {
            return;
        };
        let works = crate::works::works(cx);
        let added = works.update(cx, |works, cx| works.add(identifier.clone(), cx));
        cx.spawn(async move |this, cx| {
            let Some(id) = added.await else {
                return;
            };
            this.update(cx, |this, cx| {
                if this.front.is_none() {
                    this.reveal(&id, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Selects the paper in the library and scrolls to its card. A paper the
    /// list does not show now is shown with all papers.
    fn reveal(&mut self, id: &str, cx: &mut Context<Self>) {
        if !self.items.iter().any(|item| item.id == id) {
            self.set_scope(Scope::All, cx);
        }
        self.bring_to_front(None, cx);
        if let Some(index) = self.items.iter().position(|item| item.id == id) {
            self.selected = Some(index);
            self.reveal_selected = true;
        }
        cx.notify();
    }

    fn next_tab(&mut self, _: &NextTab, _: &mut Window, cx: &mut Context<Self>) {
        let count = self.tabs.len() + 1;
        let position = self.front.map_or(0, |tab| tab + 1);
        let next = (position + 1) % count;
        self.bring_to_front(next.checked_sub(1), cx);
    }

    fn previous_tab(&mut self, _: &PreviousTab, _: &mut Window, cx: &mut Context<Self>) {
        let count = self.tabs.len() + 1;
        let position = self.front.map_or(0, |tab| tab + 1);
        let previous = (position + count - 1) % count;
        self.bring_to_front(previous.checked_sub(1), cx);
    }

    /// Opens the `nth` paper (0 based) that has a PDF. For `--bench`.
    #[cfg_attr(not(feature = "bench"), allow(dead_code))]
    pub fn open_nth_pdf(&mut self, nth: usize, cx: &mut Context<Self>) -> bool {
        let index = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.has_pdf)
            .nth(nth)
            .map(|(index, _)| index);
        if let Some(index) = index {
            self.open(index, cx);
        }
        index.is_some()
    }

    #[cfg_attr(not(feature = "bench"), allow(dead_code))]
    pub fn front_first_page_at(&self, cx: &App) -> Option<std::time::Instant> {
        self.front_reader()?.read(cx).first_page_at
    }

    #[cfg_attr(not(feature = "bench"), allow(dead_code))]
    pub fn front_page(&self, cx: &App) -> Option<usize> {
        Some(self.front_reader()?.read(cx).current_page())
    }

    #[cfg_attr(not(feature = "bench"), allow(dead_code))]
    pub fn tab_count(&self) -> usize {
        self.tabs.len()
    }

    /// Lies over `part` of the selected card or row, to tell Quick Look where
    /// the paper is on screen.
    #[cfg(target_os = "macos")]
    fn place_marker(&self, selected: bool, part: Bounds<Pixels>) -> Option<Canvas<()>> {
        let panel = self.quick_look.as_ref().filter(|_| selected)?;
        Some(panel.place_marker(part))
    }

    #[cfg(not(target_os = "macos"))]
    fn place_marker(&self, _: bool, _: Bounds<Pixels>) -> Option<Div> {
        None
    }

    fn render_row(&mut self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let cards = self.grid.row(index, self.items.len());
        let width = self.grid.sheet_width;
        let mut line = div()
            .flex()
            .gap(px(metrics::CARD_GAP))
            .px(metrics::LIBRARY_PADDING)
            .pb(metrics::ROW_GAP)
            // Inside the list, so a selected card's frame is not clipped.
            .when(index == 0, |line| line.pt(metrics::LIBRARY_PADDING))
            .when(cards.end == self.items.len(), |line| {
                line.pb(metrics::LIBRARY_PADDING)
            });
        for card_index in cards {
            let item = &self.items[card_index];
            let selected = self.selected == Some(card_index);
            let picture = item.pdf_id.as_deref().and_then(|id| {
                self.previews
                    .update(cx, |previews, cx| previews.picture(id, cx))
            });
            let menu = self.paper_menu(&item.id, cx);
            let id = item.id.clone();
            let place = self.place_marker(selected, cards::sheet_bounds(width));
            line = line.child(
                div()
                    .id(("paper-menu", card_index))
                    .flex_none()
                    .mx(px(self.grid.inset))
                    .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                        this.drop_on_paper(&id, paths, window, cx)
                    }))
                    .child(
                        cards::card(card_index, item, picture, width, selected, cx)
                            .children(place)
                            .id(card_index)
                            .role(Role::ListItem)
                            .aria_label(item.title.clone())
                            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                                this.selected = Some(card_index);
                                if event.click_count() == 2 {
                                    this.open(card_index, cx);
                                }
                                cx.notify();
                            }))
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, _, _, cx| {
                                    this.selected = Some(card_index);
                                    cx.notify();
                                }),
                            )
                            .on_drag(DraggedPaper::of(item), DraggedPaper::view)
                            .test_support(),
                    )
                    .context_menu(menu)
                    .occlude(true),
            );
        }
        line.into_any_element()
    }

    /// The names of the item's collections, in the sidebar's order, and of
    /// its tags, in alphabetical order.
    /// The collection or tag the library shows is left out, since every
    /// paper in it would repeat it.
    fn labels(&self, item: &ItemRow, cx: &App) -> cards::Labels {
        let shown = |id: &str| match &self.query.scope {
            Scope::Collection { id: scope } | Scope::Tag { id: scope } => scope == id,
            _ => false,
        };
        cards::Labels {
            collections: self
                .collections
                .iter()
                .filter(|node| item.collection_ids.contains(&node.id) && !shown(&node.id))
                .map(|node| node.name.clone().into())
                .collect(),
            tags: self
                .tags
                .iter()
                .filter(|tag| item.tag_ids.contains(&tag.id) && !shown(&tag.id))
                .map(|tag| {
                    let color = crate::theme::tag_color(tag.color.as_deref(), cx);
                    (tag.name.clone().into(), color)
                })
                .collect(),
        }
    }

    fn render_list_row(&mut self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(item) = self.items.get(index) else {
            return div().into_any_element();
        };
        let menu = self.paper_menu(&item.id, cx);
        let (id, has_pdf) = (item.id.clone(), item.has_pdf);
        let drop_target = cx.theme().list_active;
        div()
            .id(("paper-menu", index))
            .w_full()
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                this.drop_on_paper(&id, paths, window, cx)
            }))
            .child(
                cards::list_row(
                    item,
                    &self.labels(item, cx),
                    self.selected == Some(index),
                    cx,
                )
                .children(
                    self.place_marker(self.selected == Some(index), cards::list_icon_bounds()),
                )
                // A PDF dropped on a paper without one is attached to it.
                .when(!has_pdf, |row| {
                    row.drag_over::<ExternalPaths>(move |row, _, _, _| row.bg(drop_target))
                })
                .id(index)
                .role(Role::ListItem)
                .aria_label(item.title.clone())
                .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                    this.selected = Some(index);
                    if event.click_count() == 2 {
                        this.open(index, cx);
                    }
                    cx.notify();
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _, _, cx| {
                        this.selected = Some(index);
                        cx.notify();
                    }),
                )
                .on_drag(DraggedPaper::of(item), DraggedPaper::view)
                .test_support(),
            )
            .context_menu(menu)
            .occlude(true)
            .into_any_element()
    }

    /// The top row of a column. It moves the window like a title bar, and
    /// the last column's row holds the window controls on Windows and Linux.
    fn top_row(window_controls: bool) -> TitleBar {
        TitleBar::new()
            .window_controls(window_controls)
            .h(metrics::TITLE_BAR_HEIGHT)
            .pl_0()
            .pr_0()
            .border_b_0()
            .bg(transparent_black())
    }

    /// A quiet icon button, as in the top rows.
    fn toolbar_button(id: impl Into<ElementId>, icon: Lucide, tooltip: &'static str) -> Button {
        Button::new(id)
            .ghost()
            .small()
            .icon(Icon::new(icon))
            .tooltip(tooltip)
    }

    /// A top row's button that runs `action`. A press on it stays with it:
    /// the row under it moves the window, and zooms it on a double click.
    /// (A dropdown's button needs no such stop: the dropdown takes the
    /// press itself.)
    fn panel_button(
        id: &'static str,
        icon: Lucide,
        tooltip: &'static str,
        action: impl Action,
    ) -> Button {
        Self::toolbar_button(id, icon, tooltip)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
    }

    /// The sidebar's top row: room for the traffic lights, the button that
    /// hides the sidebar, and at its end the buttons that add a paper by
    /// DOI and open the command palette.
    fn sidebar_header(&self, window: &Window) -> impl IntoElement {
        Self::top_row(false).child(
            div()
                .flex_1()
                .h_full()
                .flex()
                .items_center()
                .pl(metrics::title_bar_start(window))
                .pr(metrics::INSET)
                .child(Self::panel_button(
                    "hide-sidebar",
                    Lucide::PanelLeft,
                    "Hide Sidebar",
                    ToggleLeftPanel,
                ))
                .child(div().flex_1())
                .child(Self::panel_button(
                    "add-by-doi",
                    Lucide::Plus,
                    "Add Paper by DOI",
                    AddByDoi,
                ))
                .child(div().w(metrics::HAIR))
                .child(Self::panel_button(
                    "command-palette",
                    Lucide::Search,
                    "Command Palette",
                    ToggleCommandPalette,
                )),
        )
    }

    /// The toolbar over the content, on the content's color with a hairline
    /// under it. The Library tab is pinned first: it never closes and names
    /// the papers the library shows. Then comes a tab per open PDF and a
    /// button that finds a paper to open. The tab in front is a raised pill;
    /// the others are quiet until hovered, with a thin line between them. On
    /// the Library tab, the sort menu and the Grid and List switch sit at
    /// the end.
    fn tab_bar(
        &self,
        window_controls: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let accent = theme.primary;
        let (bar, border, idle_fg, active_fg, hover) = (
            theme.background,
            theme.border,
            theme.muted_foreground,
            theme.foreground,
            theme.foreground.opacity(0.05),
        );
        let raised = crate::theme::raised(cx);
        let tab = move |id: ElementId, icon: Lucide, label: &SharedString, front: bool| {
            let color = if front { active_fg } else { idle_fg };
            div()
                .id(id)
                .role(Role::Tab)
                .aria_label(label.clone())
                .flex_none()
                .h(metrics::TAB_HEIGHT)
                .px(metrics::GAP)
                .flex()
                .items_center()
                .gap(metrics::GAP)
                .rounded(metrics::RADIUS)
                .border_1()
                .text_body()
                .text_color(color)
                .when(front, |tab| {
                    tab.bg(raised).border_color(border.opacity(0.7)).shadow_xs()
                })
                .when(!front, |tab| {
                    tab.border_color(transparent_black())
                        .hover(|tab| tab.bg(hover).text_color(active_fg))
                })
                // A press on a tab must not move the window. On Windows a
                // press on the bar starts the system move loop, which
                // swallows the release, unless the tab occludes it.
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .child(Icon::new(icon).size(metrics::ICON_SIZE).text_color(color))
        };
        // The thin line between two tabs; it hides beside the tab in front.
        let separator = move |shown: bool| {
            div()
                .flex_none()
                .w(px(1.))
                .h(metrics::SEPARATOR_HEIGHT)
                .mx(metrics::HAIR)
                .when(shown, |line| line.bg(border))
        };
        let scope_title = SharedString::from(self.scope_title());
        let library = tab(
            "tab-library".into(),
            Lucide::LibraryBig,
            &scope_title,
            self.front.is_none(),
        )
        .child(tab_title(scope_title))
        .max_w(metrics::TAB_MAX_WIDTH)
        .on_click(cx.listener(|this, _, _, cx| this.bring_to_front(None, cx)))
        .test_support();
        let mut tabs = vec![library.into_any_element()];
        for (index, open) in self.tabs.iter().enumerate() {
            let front = self.front == Some(index);
            let after_front = index
                .checked_sub(1)
                .map_or(self.front.is_none(), |previous| {
                    self.front == Some(previous)
                });
            tabs.push(separator(!front && !after_front).into_any_element());
            let group = SharedString::from(format!("tab-{index}"));
            let titles = open.titles(cx);
            let active = open.active().read(cx);
            // How far into the PDF the reader is, once its pages are in.
            let read = match active.page_count() {
                0 => None,
                pages => Some((active.current_page() + 1) as f32 / pages as f32),
            };
            // Dropped on the pages, it shows there beside the PDF in front.
            let dragged = DraggedPaper {
                id: active.item_id.clone(),
                title: active.title.clone(),
                grab: Point::default(),
            };
            tabs.push(
                tab(
                    ("tab", index).into(),
                    if open.is_split() {
                        Lucide::Columns2
                    } else {
                        Lucide::FileText
                    },
                    &titles.join(" and ").into(),
                    front,
                )
                .group(group.clone())
                .relative()
                .flex_shrink(1.)
                .min_w(metrics::TAB_MIN_WIDTH)
                // The tab of a split names both PDFs.
                .max_w(metrics::TAB_MAX_WIDTH * titles.len() as f32)
                .pr(metrics::TIGHT)
                .child(self.tab_titles(index, cx))
                .on_click(cx.listener(move |this, _, _, cx| this.bring_to_front(Some(index), cx)))
                .on_mouse_up(
                    MouseButton::Middle,
                    cx.listener(move |this, _, _, cx| this.close_tab(index, cx)),
                )
                // The close button shows on the tab in front and on hover.
                .child(
                    div()
                        .flex_none()
                        .when(!front, |close| {
                            close
                                .invisible()
                                .group_hover(group, |close| close.visible())
                        })
                        .child(
                            Button::new(("close-tab", index))
                                .ghost()
                                .xsmall()
                                .icon(Icon::new(Lucide::X))
                                .tooltip("Close Tab")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.close_tab(index, cx);
                                })),
                        ),
                )
                // The reading progress, a thin line along the tab's bottom.
                .when_some(read, |tab, read| {
                    tab.child(
                        div()
                            .absolute()
                            .left(metrics::GAP)
                            .right(metrics::GAP)
                            .bottom(metrics::HAIR)
                            .h(metrics::HAIR)
                            .rounded_full()
                            .bg(border.opacity(0.7))
                            .child(
                                div()
                                    .h_full()
                                    .w(relative(read.min(1.)))
                                    .rounded_full()
                                    .bg(accent),
                            ),
                    )
                })
                .on_drag(dragged, DraggedPaper::view)
                .test_support()
                .context_menu(self.tab_menu(index, cx))
                .into_any_element(),
            );
        }
        let last_is_front = match self.front {
            None => self.tabs.is_empty(),
            Some(front) => front + 1 == self.tabs.len(),
        };
        tabs.push(separator(!last_is_front).into_any_element());
        tabs.push(
            Self::panel_button(
                "open-paper",
                Lucide::Plus,
                "Open a Paper",
                ToggleCommandPalette,
            )
            .into_any_element(),
        );
        let library_front = self.front.is_none();
        Self::top_row(window_controls)
            .bg(bar)
            .border_b_1()
            .border_color(border.opacity(0.6))
            .child(
                // TitleBar's inner bar does not shrink below its content.
                // A zero base width keeps many tabs from widening it; the
                // tabs scroll instead.
                div()
                    .w_0()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    // The hairline under the bar takes its last pixel, so
                    // this keeps the row's middle where the sidebar's and
                    // the traffic lights' is.
                    .pt(px(1.))
                    .flex()
                    .items_center()
                    .gap(metrics::HAIR)
                    .px(metrics::GAP)
                    .when(!self.left_open, |row| {
                        row.pl(metrics::title_bar_start(window))
                            .child(Self::panel_button(
                                "show-sidebar",
                                Lucide::PanelLeft,
                                "Show Sidebar",
                                ToggleLeftPanel,
                            ))
                    })
                    .child(
                        div()
                            .id("tabs")
                            .role(Role::TabList)
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .items_center()
                            .overflow_x_scroll()
                            .children(tabs),
                    )
                    .when(library_front, |row| {
                        row.child(self.sort_button(cx)).child(self.view_switch(cx))
                    })
                    .when(!library_front, |row| row.child(self.split_button(cx)))
                    // A new version, its install, or the restart.
                    .when_some(update::tab_bar_item(cx), |row, item| {
                        row.child(div().flex_none().pl(metrics::GAP).child(item))
                    })
                    .when(library_front && !self.right_open, |row| {
                        row.child(Self::panel_button(
                            "show-inspector",
                            Lucide::PanelRight,
                            "Show Inspector",
                            ToggleRightPanel,
                        ))
                    }),
            )
    }

    /// The sort menu: the column the library sorts by, and its direction.
    fn sort_button(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let (sort, ascending) = (self.query.sort, self.query.ascending);
        Self::toolbar_button("sort", Lucide::ListFilter, "Sort By").dropdown_menu_with_anchor(
            Anchor::TopRight,
            move |mut menu: PopupMenu, _, _| {
                let set = |this: &WeakEntity<Self>, sort, ascending| {
                    let this = this.clone();
                    move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                        _ = this.update(cx, |this, cx| this.set_sort(sort, ascending, cx));
                    }
                };
                menu = menu.label("Sort By");
                for (label, column) in SORT_COLUMNS {
                    menu = menu.item(
                        PopupMenuItem::new(label)
                            .checked(sort == column)
                            .on_click(set(&this, column, ascending)),
                    );
                }
                menu.separator()
                    .item(
                        PopupMenuItem::new("Ascending")
                            .checked(ascending)
                            .on_click(set(&this, sort, true)),
                    )
                    .item(
                        PopupMenuItem::new("Descending")
                            .checked(!ascending)
                            .on_click(set(&this, sort, false)),
                    )
            },
        )
    }

    /// The Grid and List switch: a recessed track with the picked view
    /// raised in it.
    fn view_switch(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (track, border, foreground, muted) = (
            theme.foreground.opacity(0.06),
            theme.border.opacity(0.7),
            theme.foreground,
            theme.muted_foreground,
        );
        let raised = crate::theme::raised(cx);
        let option = |view: LibraryView, icon: Lucide, label: &'static str| {
            let picked = self.view == view;
            div()
                .id(label)
                .role(Role::RadioButton)
                .aria_label(label)
                .w(metrics::VIEW_BUTTON_WIDTH)
                .h(metrics::VIEW_BUTTON_HEIGHT)
                .flex()
                .items_center()
                .justify_center()
                .rounded(metrics::RADIUS)
                .border_1()
                .border_color(transparent_black())
                .when(picked, |button| {
                    button.bg(raised).border_color(border).shadow_xs()
                })
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                })
                .tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(label).build(window, cx)
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.view = view;
                    this.reveal_selected = true;
                    cx.notify();
                }))
                .child(
                    Icon::new(icon)
                        .size(metrics::ICON_SIZE)
                        .text_color(if picked { foreground } else { muted }),
                )
                .test_support()
        };
        div()
            .id("library-view")
            .role(Role::RadioGroup)
            .flex_none()
            .ml(metrics::TIGHT)
            .p(metrics::HAIR)
            .flex()
            .gap(metrics::HAIR)
            .rounded(metrics::RADIUS + metrics::HAIR)
            .bg(track)
            .child(option(LibraryView::Grid, Lucide::LayoutGrid, "Grid"))
            .child(option(LibraryView::List, Lucide::List, "List"))
    }

    fn set_sort(&mut self, sort: SortColumn, ascending: bool, cx: &mut Context<Self>) {
        self.query.sort = sort;
        self.query.ascending = ascending;
        // The selection follows its paper to its new place.
        self.reload(&[EngineEvent::Items]);
        self.reveal_selected = true;
        cx.notify();
    }

    /// The left panel. On the Library tab it lists the library's scopes,
    /// collections, and tags; on a reader tab it shows that PDF's pages,
    /// contents, highlights, notes, references, or details.
    fn sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = match self.front_reader().cloned() {
            Some(reader) => self.reader_sidebar(&reader, window, cx),
            None => div()
                .id("sidebar")
                .flex_1()
                .min_h_0()
                .pb(metrics::GAP)
                .overflow_y_scroll()
                .child(self.library_sidebar(cx))
                .into_any_element(),
        };
        div()
            .w(self.sidebar_width)
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(crate::theme::sidebar_background(cx))
            .text_color(cx.theme().sidebar_foreground)
            .child(self.sidebar_header(window))
            .child(body)
    }

    fn library_sidebar(&self, cx: &mut Context<Self>) -> AnyElement {
        let (muted, warning) = (cx.theme().muted_foreground, cx.theme().warning);
        let drop_target = cx.theme().drop_target;
        let workspace = cx.entity().downgrade();
        let scope_row = |id: ElementId,
                         icon: Lucide,
                         label: SharedString,
                         count: usize,
                         scope: Scope,
                         depth: i64| {
            let selected = self.query.scope == scope;
            sidebar_row(id, Some(icon), label, selected, depth, cx)
                .child(count_label(count, muted))
                .on_click(cx.listener(move |this, _, _, cx| this.set_scope(scope.clone(), cx)))
                .test_support()
        };
        let field = self
            .name_field
            .as_ref()
            .map(|field| (&field.naming, &field.input));
        let renaming =
            |scope: &Scope| matches!(field, Some((Naming::Rename(renamed), _)) if renamed == scope);
        // Escape drops the name.
        let escapable = |field: Div| {
            field
                // The field's own Escape, which would clear its selection.
                .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                    cx.stop_propagation();
                    this.end_naming(window, cx);
                }))
                .into_any_element()
        };
        let field_row = |input, icon, depth| escapable(name_field_row(input, icon, depth, cx));
        // A new collection's field shows where the collection will: after
        // the last collection in its parent.
        let new_collection_at = match field {
            Some((Naming::NewCollection { parent: None }, _)) => Some((self.collections.len(), 0)),
            Some((
                Naming::NewCollection {
                    parent: Some(parent),
                },
                _,
            )) => subtree_end(&self.collections, parent),
            _ => None,
        };
        let add_collection = Self::toolbar_button("add-collection", Lucide::Plus, "New Collection")
            .xsmall()
            .on_click(cx.listener(|this, _, window, cx| {
                this.start_naming(Naming::NewCollection { parent: None }, window, cx)
            }));
        let mut collections = Vec::with_capacity(self.collections.len() + 1);
        for (index, node) in self.collections.iter().enumerate() {
            if let Some((at, depth)) = new_collection_at
                && at == index
                && let Some((_, input)) = field
            {
                collections.push(field_row(input, Lucide::Folder, depth));
            }
            let scope = Scope::Collection {
                id: node.id.clone(),
            };
            let icon = if self.query.scope == scope {
                Lucide::FolderOpen
            } else {
                Lucide::Folder
            };
            if renaming(&scope) {
                if let Some((_, input)) = field {
                    collections.push(field_row(input, icon, node.depth));
                }
                continue;
            }
            let id = node.id.clone();
            let menu = {
                let (workspace, id) = (workspace.clone(), id.clone());
                move |menu, _: &mut Window, _: &mut Context<PopupMenu>| {
                    sidebar_menu::collection_menu(menu, &id, &workspace)
                }
            };
            collections.push(
                scope_row(
                    ElementId::Name(format!("collection-{id}").into()),
                    icon,
                    node.name.clone().into(),
                    node.item_count.max(0) as usize,
                    scope,
                    node.depth,
                )
                .drag_over::<DraggedPaper>(move |row, _, _, _| row.bg(drop_target))
                .on_drop(cx.listener(move |this, paper: &DraggedPaper, _, _| {
                    this.add_to_collection(&id, paper)
                }))
                .context_menu(menu)
                .into_any_element(),
            );
        }
        if let Some((at, depth)) = new_collection_at
            && at == self.collections.len()
            && let Some((_, input)) = field
        {
            collections.push(field_row(input, Lucide::Folder, depth));
        }
        let filter = self.tag_filter.as_ref().map(|filter| &filter.input);
        let wanted = filter.map_or(String::new(), |input| plain(input.read(cx).value().trim()));
        let mut tags: Vec<(&Tag, Scope)> = self
            .tags
            .iter()
            .map(|tag| (tag, Scope::Tag { id: tag.id.clone() }))
            // The tag being renamed shows whatever the filter, since its
            // field is in its chip.
            .filter(|(tag, scope)| plain(&tag.name).contains(&wanted) || renaming(scope))
            .collect();
        // The engine lists tags by name, and tags with as many papers stay
        // in that order.
        tags.sort_by_key(|(tag, _)| Reverse(tag.item_count));
        let no_match = tags.is_empty();
        let tags = tags.into_iter().map(|(tag, scope)| {
            let color = crate::theme::tag_color(tag.color.as_deref(), cx).unwrap_or(muted);
            let count = tag.item_count.max(0) as usize;
            if renaming(&scope)
                && let Some((_, input)) = field
            {
                let width = self.sidebar_width - (metrics::TAGS_INSET + metrics::GAP) * 2.;
                return escapable(tag_name_field(input, count, color, width, cx));
            }
            let menu = {
                let (workspace, id) = (workspace.clone(), tag.id.clone());
                move |menu, window: &mut Window, cx: &mut Context<PopupMenu>| {
                    let tag = workspace.upgrade().and_then(|workspace| {
                        workspace
                            .read(cx)
                            .tags
                            .iter()
                            .find(|tag| tag.id == id)
                            .cloned()
                    });
                    match tag {
                        Some(tag) => sidebar_menu::tag_menu(menu, &tag, &workspace, window, cx),
                        None => menu,
                    }
                }
            };
            let name = SharedString::from(&tag.name);
            let selected = self.query.scope == scope;
            tag_chip(tag_label(name.clone(), count), color, selected, cx)
                .id(ElementId::Name(format!("tag-{}", tag.id).into()))
                .role(Role::Link)
                .aria_label(name)
                .on_click(cx.listener(move |this, _, _, cx| this.set_scope(scope.clone(), cx)))
                .test_support()
                .context_menu(menu)
                .into_any_element()
        });
        let filter_tags = Self::toolbar_button("filter-tags", Lucide::Search, "Filter Tags")
            .xsmall()
            .selected(filter.is_some())
            .on_click(cx.listener(|this, _, window, cx| this.toggle_tag_filter(window, cx)));
        let filter = filter.map(|input| {
            div()
                .px(metrics::TAGS_INSET)
                .py(metrics::TIGHT)
                .capture_action(cx.listener(|this, _: &Escape, window, cx| {
                    cx.stop_propagation();
                    this.toggle_tag_filter(window, cx);
                }))
                .child(Input::new(input).small())
        });
        div()
            .child(group_label("Library", cx))
            .children(
                LIBRARY_SCOPES
                    .into_iter()
                    .zip(self.scope_counts)
                    .filter_map(|((label, icon, scope), count)| {
                        // An empty list is not worth a row, unless it is the
                        // list that shows.
                        if count == 0 && scope != Scope::All && self.query.scope != scope {
                            return None;
                        }
                        let id = ElementId::Name(format!("scope-{label}").into());
                        if scope != Scope::NeedsMetadata {
                            let row = scope_row(id, icon, label.into(), count, scope, 0);
                            return Some(row.into_any_element());
                        }
                        // These papers wait for the user, so their count stands
                        // out.
                        let selected = self.query.scope == scope;
                        let row =
                            sidebar_row(id, Some(icon), label.into(), selected, 0, cx)
                                .child(count_badge(count, warning))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.set_scope(scope.clone(), cx)
                                }))
                                .test_support();
                        Some(row.into_any_element())
                    }),
            )
            .child(group_label("Collections", cx).child(add_collection))
            .children(collections)
            .when(!self.tags.is_empty(), |list| {
                list.child(group_label("Tags", cx).child(filter_tags))
                    .children(filter)
                    .child(
                        div()
                            .px(metrics::TAGS_INSET)
                            .pt(metrics::TIGHT)
                            .flex()
                            .flex_wrap()
                            .gap(metrics::SNUG)
                            .children(tags),
                    )
                    .when(no_match, |list| {
                        list.child(empty_note("No tags match.", cx))
                    })
            })
            .into_any_element()
    }

    /// Shows the field that filters the tags, or closes it, which shows all
    /// tags again.
    fn toggle_tag_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.notify();
        if self.tag_filter.take().is_some() {
            window.focus(&self.focus, cx);
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("Filter Tags"));
        input.update(cx, |input, cx| input.focus(window, cx));
        let events = cx.subscribe(&input, |_, _, event, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        self.tag_filter = Some(TagFilter {
            input,
            _events: events,
        });
    }

    /// Does a command of a collection's or a tag's menu, or of the palette.
    pub fn run_sidebar_command(
        &mut self,
        command: &SidebarCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match command {
            SidebarCommand::NewCollection { parent } => self.start_naming(
                Naming::NewCollection {
                    parent: parent.clone(),
                },
                window,
                cx,
            ),
            SidebarCommand::Rename(scope) => {
                self.start_naming(Naming::Rename(scope.clone()), window, cx)
            }
            SidebarCommand::Delete(scope) => self.ask_delete_scope(scope, window, cx),
            SidebarCommand::ExportBibtex { collection } => {
                self.export_collection(collection, window, cx)
            }
            SidebarCommand::TagWithTopics { collection } => {
                let ids = self.collection_papers(collection);
                self.tag_with_topics(ids, window, cx);
            }
            SidebarCommand::SetTagColor { tag, color } => {
                if let Err(error) = self.engine.set_tag_color(tag, *color) {
                    eprintln!("paper-app: cannot change the tag's color: {error}");
                }
            }
        }
    }

    /// Shows a name field for a new collection, or in place of the row of
    /// the collection or tag to rename, with its name selected. Return, or
    /// a click elsewhere, saves the name; Escape drops it.
    fn start_naming(&mut self, naming: Naming, window: &mut Window, cx: &mut Context<Self>) {
        // The field shows in the library's sidebar.
        self.left_open = true;
        self.bring_to_front(None, cx);
        if let Some(field) = &self.name_field {
            if field.naming == naming {
                field.input.update(cx, |input, cx| input.focus(window, cx));
                return;
            }
            self.end_naming(window, cx);
        }
        let (placeholder, name) = match &naming {
            Naming::NewCollection { .. } => ("Collection Name", String::new()),
            Naming::Rename(scope @ Scope::Tag { .. }) => {
                (TAG_NAME_PLACEHOLDER, self.scope_name(scope))
            }
            Naming::Rename(scope) => ("Collection Name", self.scope_name(scope)),
        };
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .default_value(name)
        });
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
        let events = cx.subscribe_in(&input, window, |this, input, event, window, cx| {
            match event {
                InputEvent::PressEnter { .. } | InputEvent::Blur => {
                    let typed = input.read(cx).value().trim().to_string();
                    if let Some(field) = this.end_naming(window, cx) {
                        this.save_name(field.naming, &typed, cx);
                    }
                }
                // A tag's chip is as wide as the name typed in it.
                InputEvent::Change => cx.notify(),
                _ => {}
            }
        });
        self.name_field = Some(NameField {
            naming,
            input,
            _events: events,
        });
        cx.notify();
    }

    /// Closes the name field and gives the keyboard back to the window, unless
    /// another field, such as the tags' filter, has taken it.
    fn end_naming(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<NameField> {
        let field = self.name_field.take()?;
        if field.input.focus_handle(cx).is_focused(window) {
            window.focus(&self.focus, cx);
        }
        cx.notify();
        Some(field)
    }

    /// Adds the collection, which the library then shows, or renames the
    /// collection or tag. An empty name changes nothing.
    fn save_name(&mut self, naming: Naming, name: &str, cx: &mut Context<Self>) {
        if name.is_empty() {
            return;
        }
        let result = match naming {
            Naming::NewCollection { parent } => self
                .engine
                .create_collection(name, parent.as_deref())
                .map(|id| self.set_scope(Scope::Collection { id }, cx)),
            Naming::Rename(Scope::Collection { id }) => self.engine.rename_collection(&id, name),
            Naming::Rename(Scope::Tag { id }) => self.engine.rename_tag(&id, name),
            Naming::Rename(_) => Ok(()),
        };
        if let Err(error) = result {
            eprintln!("paper-app: cannot name {name}: {error}");
        }
    }

    /// Asks, then deletes the collection and its subcollections, or takes
    /// the tag off its papers. The papers stay in the library.
    fn ask_delete_scope(&mut self, scope: &Scope, window: &mut Window, cx: &mut Context<Self>) {
        let description: SharedString = match scope {
            Scope::Collection { id }
                if self
                    .collections
                    .iter()
                    .any(|node| node.parent_id.as_deref() == Some(id)) =>
            {
                "Its subcollections are deleted too. The papers in them stay in your library."
                    .into()
            }
            Scope::Collection { .. } => "The papers in it stay in your library.".into(),
            Scope::Tag { id } => {
                let count = self
                    .tags
                    .iter()
                    .find(|tag| &tag.id == id)
                    .map_or(0, |tag| tag.item_count);
                match count {
                    1 => "It is taken off 1 paper. The paper stays in your library.".into(),
                    count => {
                        format!("It is taken off {count} papers. The papers stay in your library.")
                            .into()
                    }
                }
            }
            _ => return,
        };
        let (this, scope) = (cx.entity().downgrade(), scope.clone());
        let name = self.scope_name(&scope);
        crate::paper_dialogs::confirm_delete(&name, description, window, cx, move |_, cx| {
            _ = this.update(cx, |this, cx| this.delete_scope(&scope, cx));
        });
    }

    fn delete_scope(&mut self, scope: &Scope, cx: &mut Context<Self>) {
        // A list that goes away leaves the library on All Papers.
        let shown_goes = match (scope, &self.query.scope) {
            (Scope::Collection { id }, Scope::Collection { id: shown }) => {
                shown == id || is_inside(&self.collections, shown, id)
            }
            (deleted, shown) => deleted == shown,
        };
        let result = match scope {
            Scope::Collection { id } => self.engine.delete_collection(id),
            Scope::Tag { id } => self.engine.delete_tag(id),
            _ => Ok(()),
        };
        match result {
            Ok(()) if shown_goes => self.set_scope(Scope::All, cx),
            Ok(()) => {}
            Err(error) => eprintln!("paper-app: cannot delete: {error}"),
        }
    }

    /// The papers right in the collection, which its list shows.
    fn collection_papers(&self, id: &str) -> Vec<String> {
        let query = ItemQuery {
            scope: Scope::Collection { id: id.to_string() },
            ..ItemQuery::default()
        };
        self.engine
            .list_items(&query)
            .map(|items| items.into_iter().map(|item| item.id).collect())
            .unwrap_or_default()
    }

    fn add_to_collection(&mut self, id: &str, paper: &DraggedPaper) {
        if let Err(error) = self
            .engine
            .add_to_collection(id, std::slice::from_ref(&paper.id))
        {
            eprintln!("paper-app: cannot add the paper to the collection: {error}");
        }
    }

    /// Asks where to save, then writes the BibTeX of the collection's papers
    /// to a `.bib` file named after it.
    fn export_collection(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.scope_name(&Scope::Collection { id: id.to_string() });
        let ids = self.collection_papers(id);
        if ids.is_empty() {
            window.push_notification(
                Notification::warning(format!("\u{201c}{name}\u{201d} has no papers to export."))
                    .title("Export BibTeX"),
                cx,
            );
            return;
        }
        // A slash or colon would make the name a path.
        let file_name = format!("{}.bib", name.replace(['/', ':'], "-"));
        let chosen = cx.prompt_for_new_path(&export_folder(), Some(&file_name));
        let engine = self.engine.clone();
        cx.spawn_in(window, async move |_, cx| {
            let Ok(Ok(Some(path))) = chosen.await else {
                return;
            };
            let file = path.display().to_string();
            let written = cx
                .background_executor()
                .spawn(async move { engine.export_bib(&ids, &file).await })
                .await;
            let notification = match written {
                Ok(count) => {
                    let papers = if count == 1 {
                        "1 paper".to_string()
                    } else {
                        format!("{count} papers")
                    };
                    let file = path
                        .file_name()
                        .map_or_else(String::new, |name| name.to_string_lossy().to_string());
                    Notification::success(format!("Exported {papers} to {file}."))
                        .on_click(move |_, _, cx| cx.reveal_path(&path))
                }
                Err(error) => {
                    Notification::error(format!("Paper could not write the file: {error}"))
                }
            };
            _ = cx.update(|window, cx| {
                window.push_notification(notification.title("Export BibTeX"), cx)
            });
        })
        .detach();
    }

    /// Asks where to save, then writes a copy of the paper's PDF with its
    /// highlights, notes, and text boxes in it, for other apps. The library's
    /// PDF stays as it is.
    pub fn export_pdf(&mut self, item: &ItemRow, window: &mut Window, cx: &mut Context<Self>) {
        const TITLE: &str = "Export PDF with Annotations";
        let Some(pdf) = item.pdf_id.clone() else {
            return;
        };
        let file = match self.engine.attachment_file(&pdf) {
            Ok(file) => PathBuf::from(file.path),
            Err(error) => {
                window.push_notification(
                    Notification::error(format!("Paper could not find the PDF: {error}"))
                        .title(TITLE),
                    cx,
                );
                return;
            }
        };
        // The library named its file after the paper, without the characters
        // that a file name cannot have.
        let stem = file.file_stem().unwrap_or_default().to_string_lossy();
        let file_name = format!("{stem} (annotated).pdf");
        let chosen = cx.prompt_for_new_path(&export_folder(), Some(&file_name));
        let engine = self.engine.clone();
        cx.spawn_in(window, async move |_, cx| {
            let Ok(Ok(Some(path))) = chosen.await else {
                return;
            };
            let file = path.display().to_string();
            let written = cx
                .background_executor()
                .spawn(async move { engine.export_pdf(&pdf, &file).await })
                .await;
            let notification = match written {
                Ok(exported) => {
                    let file = path
                        .file_name()
                        .map_or_else(String::new, |name| name.to_string_lossy().to_string());
                    Notification::success(exported_message(&file, exported))
                        .on_click(move |_, _, cx| cx.reveal_path(&path))
                }
                Err(error) => {
                    Notification::error(format!("Paper could not export the PDF: {error}"))
                }
            };
            _ = cx.update(|window, cx| window.push_notification(notification.title(TITLE), cx));
        })
        .detach();
    }

    /// Asks Jev which of the library's topics each paper is about, and tags
    /// the papers with them. A notification tells what it added.
    pub fn tag_with_topics(
        &mut self,
        ids: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        struct TopicsNotification;
        if ids.is_empty() {
            window.push_notification(
                Notification::warning("This collection has no papers to tag.")
                    .title("Tag with Topics")
                    .id::<TopicsNotification>(),
                cx,
            );
            return;
        }
        let asked = ids.len();
        let choosing = if asked == 1 {
            "Choosing topics\u{2026}".to_string()
        } else {
            format!("Choosing topics for {asked} papers\u{2026}")
        };
        window.push_notification(
            Notification::info(choosing)
                .title("Tag with Topics")
                .autohide(false)
                .id::<TopicsNotification>(),
            cx,
        );
        let engine = self.engine.clone();
        cx.spawn_in(window, async move |_, cx| {
            let tagged = cx
                .background_executor()
                .spawn(async move { engine.tag_with_topics(&ids).await })
                .await;
            let notification = match tagged {
                Ok(tagged) => Notification::success(topics_message(&tagged, asked)),
                // The missing key is a sentence of its own.
                Err(paper_engine::PaperError::Settings { message }) => Notification::error(message),
                Err(error) => Notification::error(error.to_string()),
            };
            _ = cx.update(|window, cx| {
                window.push_notification(
                    notification
                        .title("Tag with Topics")
                        .id::<TopicsNotification>(),
                    cx,
                )
            });
        })
        .detach();
    }

    fn show_reader_panel(&mut self, panel: ReaderPanel, cx: &mut Context<Self>) {
        self.left_open = true;
        self.reader_panel = panel;
        cx.notify();
    }

    fn reader_sidebar(
        &mut self,
        reader: &Entity<Reader>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let (foreground, muted, selected_bg, hover) = (
            theme.sidebar_foreground,
            theme.muted_foreground,
            theme.sidebar_accent,
            theme.list_hover,
        );
        let lacks_outline = reader.read(cx).lacks_outline();
        let active = self.reader_panel.shown(lacks_outline);
        let modes = div()
            .id("reader-panels")
            .role(Role::TabList)
            .mx(metrics::GAP)
            .flex()
            .gap(metrics::HAIR)
            .children(ReaderPanel::ALL.into_iter().map(|panel| {
                let selected = active == panel;
                let tooltip = if panel == ReaderPanel::Contents && lacks_outline {
                    "This PDF has no table of contents. Show pages instead."
                } else {
                    panel.label()
                };
                div()
                    .id(panel.label())
                    .role(Role::Tab)
                    .aria_label(panel.label())
                    .flex_1()
                    .h(metrics::SIDEBAR_ROW_HEIGHT)
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(metrics::RADIUS)
                    .when(selected, |mode| mode.bg(selected_bg))
                    .when(!selected, |mode| mode.hover(|mode| mode.bg(hover)))
                    .tooltip(move |window, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tooltip).build(window, cx)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.show_reader_panel(panel, cx);
                    }))
                    .child(
                        Icon::new(panel.icon())
                            .size(metrics::ICON_SIZE)
                            .text_color(if selected { foreground } else { muted }),
                    )
                    .test_support()
            }));
        let body = match active {
            ReaderPanel::Pages => reader.update(cx, |reader, cx| reader.thumbnail_strip(cx)),
            ReaderPanel::Contents => Self::contents(reader, cx),
            ReaderPanel::Highlights => Self::highlights(reader, cx),
            ReaderPanel::Notes => self.notes(reader, window, cx),
            ReaderPanel::References => crate::references::panel(reader, window, cx),
            ReaderPanel::Details => div()
                .id(("reader-details", reader.entity_id()))
                .size_full()
                .child(self.inspector(cx))
                .into_any_element(),
        };
        let label = group_label(active.label(), cx)
            .flex()
            .items_center()
            .justify_between()
            .when(active == ReaderPanel::Notes, |label| {
                label.child(self.note_preview_button(cx))
            })
            .when(
                active == ReaderPanel::Highlights && !reader.read(cx).annotations().is_empty(),
                |label| label.child(Self::export_pdf_button()),
            );
        let body = if active.scrolls() {
            div()
                .id("reader-panel")
                .flex_1()
                .min_h_0()
                .pb(metrics::GAP)
                .overflow_y_scroll()
                .child(body)
        } else {
            div()
                .id("reader-panel")
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(body)
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(modes)
            .child(label)
            .child(body)
            .into_any_element()
    }

    /// Gives back the thumbnails of a Pages strip that left the screen: on
    /// another panel, another tab, or with the sidebar hidden.
    fn release_hidden_strip(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let strip = self
            .front_reader()
            .filter(|reader| {
                self.left_open
                    && self.reader_panel.shown(reader.read(cx).lacks_outline())
                        == ReaderPanel::Pages
            })
            .map(Entity::downgrade);
        if strip == self.strip {
            return;
        }
        if let Some(hidden) = self.strip.take().and_then(|strip| strip.upgrade()) {
            hidden.update(cx, |reader, cx| reader.release_thumbnails(window, cx));
        }
        self.strip = strip;
    }

    /// The PDF's table of contents. The section that holds the page at the
    /// top of the screen is selected.
    fn contents(reader: &Entity<Reader>, cx: &mut Context<Self>) -> AnyElement {
        let (outline, current) = {
            let reader = reader.read(cx);
            (reader.outline().to_vec(), reader.current_page())
        };
        let active = outline
            .iter()
            .rposition(|item| item.page.is_some_and(|page| page <= current));
        div()
            .children(outline.into_iter().enumerate().map(|(index, item)| {
                let reader = reader.clone();
                let page = item.page;
                sidebar_row(
                    ("outline", index).into(),
                    None,
                    item.title.into(),
                    Some(index) == active,
                    item.depth as i64,
                    cx,
                )
                .on_click(move |_, _, cx| {
                    if let Some(page) = page {
                        reader.update(cx, |reader, cx| reader.go_to_page(page, cx));
                    }
                })
                .test_support()
            }))
            .into_any_element()
    }

    /// The PDF's highlights and text boxes in page order, each with its
    /// color, its text, and its page. A click shows its page.
    fn highlights(reader: &Entity<Reader>, cx: &mut Context<Self>) -> AnyElement {
        let mut annotations = reader.read(cx).annotations().to_vec();
        // A new text box shows once it has text.
        annotations.retain(|annotation| {
            annotation.kind != AnnotationKind::Text
                || annotation
                    .comment
                    .as_ref()
                    .is_some_and(|text| !text.is_empty())
        });
        if annotations.is_empty() {
            return empty_note(
                "Select text in the PDF and highlight it, or add a text box.",
                cx,
            );
        }
        annotations.sort_by_key(|annotation| annotation.page_index);
        let theme = cx.theme();
        let (muted, hover) = (theme.muted_foreground, theme.list_hover);
        div()
            .flex()
            .flex_col()
            .gap(metrics::HAIR)
            .children(annotations.into_iter().map(|annotation| {
                let reader = reader.clone();
                let page = annotation.page_index.max(0) as usize;
                let text = annotation
                    .selected_text
                    .clone()
                    .or_else(|| annotation.comment.clone())
                    .unwrap_or_default();
                div()
                    .id(ElementId::Name(annotation.id.clone().into()))
                    .role(Role::Link)
                    .aria_label(text.clone())
                    .mx(metrics::GAP)
                    .px(metrics::GAP)
                    .py(metrics::SNUG)
                    .flex()
                    .gap(metrics::GAP)
                    .rounded(metrics::RADIUS)
                    .hover(|row| row.bg(hover))
                    .on_click(move |_, _, cx| {
                        reader.update(cx, |reader, cx| reader.go_to_page(page, cx));
                    })
                    .child(
                        div()
                            .flex_none()
                            .w(metrics::MARK_WIDTH)
                            .rounded_full()
                            .bg(crate::markup::color(&annotation.color)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(metrics::HAIR)
                            .child(div().text_small().line_clamp(3).child(text))
                            .child(
                                div()
                                    .text_small()
                                    .text_color(muted)
                                    .child(format!("Page {}", page + 1)),
                            ),
                    )
                    .test_support()
            }))
            .into_any_element()
    }

    /// The button beside the Annotations label that saves a copy of the PDF
    /// with them in it.
    fn export_pdf_button() -> Button {
        Button::new("export-pdf")
            .ghost()
            .xsmall()
            .icon(Icon::new(Lucide::FileDown))
            .tooltip_with_action("Export PDF with Annotations", &ExportPdf, None)
            .on_click(|_, window, cx| window.dispatch_action(Box::new(ExportPdf), cx))
    }

    /// The paper's note, to edit or rendered.
    fn notes(
        &mut self,
        reader: &Entity<Reader>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let item_id = reader.read(cx).item_id.clone();
        let note = match self
            .notes
            .iter()
            .find(|note| note.read(cx).item_id() == item_id)
        {
            Some(note) => note.clone(),
            None => {
                let engine = self.engine.clone();
                let note = cx.new(|cx| NoteEditor::new(engine, item_id, window, cx));
                cx.observe(&note, |_, _, cx| cx.notify()).detach();
                self.notes.push(note.clone());
                note
            }
        };
        let preview = self.note_preview;
        note.update(cx, |note, cx| note.view(preview, window, cx))
    }

    /// Gives the keyboard back to the window when it is in a note editor or
    /// in the tags' filter and that no longer shows, after a tab switch, a
    /// change of view, or with the sidebar hidden. Keys reach the window's
    /// shortcuts only through the element in focus, so a hidden field would
    /// keep them all.
    fn release_hidden_field(&self, window: &mut Window, cx: &mut App) {
        let shown = self
            .front_reader()
            .filter(|_| {
                self.left_open && self.reader_panel == ReaderPanel::Notes && !self.note_preview
            })
            .map(|reader| reader.read(cx).item_id.as_str());
        let hidden_note = self.notes.iter().any(|note| {
            let note = note.read(cx);
            Some(note.item_id()) != shown && note.focus_handle(cx).is_focused(window)
        });
        let filter_shows = self.left_open && self.front.is_none() && !self.tags.is_empty();
        let hidden_filter = !filter_shows
            && self
                .tag_filter
                .as_ref()
                .is_some_and(|filter| filter.input.focus_handle(cx).is_focused(window));
        if hidden_note || hidden_filter {
            window.focus(&self.focus, cx);
        }
    }

    /// The button beside the Notes label that switches between the editor
    /// and the rendered note.
    fn note_preview_button(&self, cx: &mut Context<Self>) -> Button {
        let (icon, tooltip) = if self.note_preview {
            (Lucide::PencilLine, "Edit Note")
        } else {
            (Lucide::Eye, "Preview Note")
        };
        Button::new("note-preview")
            .ghost()
            .xsmall()
            .icon(Icon::new(icon))
            .tooltip_with_action(tooltip, &ToggleNotePreview, None)
            .on_click(cx.listener(|this, _, window, cx| {
                this.toggle_note_preview(&ToggleNotePreview, window, cx)
            }))
    }

    /// Shows the front PDF's note rendered, or back in the editor with the
    /// keyboard in it.
    fn toggle_note_preview(
        &mut self,
        _: &ToggleNotePreview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(item_id) = self
            .front_reader()
            .map(|reader| reader.read(cx).item_id.clone())
        else {
            return;
        };
        if self.left_open && self.reader_panel == ReaderPanel::Notes {
            self.note_preview = !self.note_preview;
        } else {
            // From elsewhere the shortcut first brings the note into view.
            self.left_open = true;
            self.reader_panel = ReaderPanel::Notes;
        }
        if !self.note_preview
            && let Some(note) = self
                .notes
                .iter()
                .find(|note| note.read(cx).item_id() == item_id)
        {
            let focus = note.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    /// The right panel beside the Library tab: the selected paper's details.
    fn inspector_panel(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = cx.theme().sidebar;
        div()
            .w(self.inspector_width)
            .flex_none()
            .h_full()
            .flex()
            .flex_col()
            .bg(panel)
            .child(
                Self::top_row(true).child(
                    div()
                        .flex_1()
                        .h_full()
                        .flex()
                        .items_center()
                        .justify_end()
                        .px(metrics::INSET)
                        .child(Self::panel_button(
                            "hide-inspector",
                            Lucide::PanelRight,
                            "Hide Inspector",
                            ToggleRightPanel,
                        )),
                ),
            )
            .child(div().flex_1().min_h_0().child(self.inspector(cx)))
    }

    /// The name of the papers the library shows now, for the Library tab.
    fn scope_title(&self) -> String {
        let name = self.scope_name(&self.query.scope);
        if self.query.text.trim().is_empty() {
            name
        } else {
            format!("Search in {name}")
        }
    }

    /// The name of a list of the sidebar.
    fn scope_name(&self, scope: &Scope) -> String {
        match scope {
            Scope::All => "All Papers".to_string(),
            Scope::Unread => "Unread".to_string(),
            Scope::RecentlyAdded => "Recently Added".to_string(),
            Scope::NoPdf => "No PDF".to_string(),
            Scope::Documents => "Documents".to_string(),
            Scope::NeedsMetadata => "Needs Metadata".to_string(),
            Scope::Collection { id } => self
                .collections
                .iter()
                .find(|node| &node.id == id)
                .map_or_else(|| "Collection".to_string(), |node| node.name.clone()),
            Scope::Tag { id } => self
                .tags
                .iter()
                .find(|tag| &tag.id == id)
                .map_or_else(|| "Tag".to_string(), |tag| tag.name.clone()),
        }
    }

    /// Adds the dropped PDFs to the library.
    fn import(&mut self, paths: &ExternalPaths, window: &mut Window, cx: &mut Context<Self>) {
        self.import_pdfs(paths.paths().to_vec(), window, cx);
    }

    /// Adds a paper for each PDF. Each row appears at once, named after its
    /// file; the engine then works out which paper it is and copies the
    /// file into the library, leaving the original where it was. Each
    /// paper's toast says how that went, and a single file's paper is
    /// selected, as a paper added by DOI is.
    fn import_pdfs(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        let pdfs: Vec<PathBuf> = paths.into_iter().filter(|path| is_pdf(path)).collect();
        let single = pdfs.len() == 1;
        for path in pdfs {
            let engine = self.engine.clone();
            cx.spawn_in(window, async move |this, cx| {
                let file = path.display().to_string();
                let imported = cx
                    .background_executor()
                    .spawn(async move { engine.import_pdf(&file).await })
                    .await;
                _ = this.update_in(cx, |this, window, cx| {
                    this.import_finished(&path, imported, single, window, cx)
                });
            })
            .detach();
        }
    }

    fn import_finished(
        &mut self,
        path: &Path,
        imported: Result<paper_engine::ImportedPdf, PaperError>,
        select: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let imported = match imported {
            Ok(imported) => imported,
            Err(PaperError::Duplicate { item_id, .. }) => {
                // The row added for the file is gone, and with it its toast.
                self.close_stale_toasts(window, cx);
                let toast = Toast::new(Tone::Warning, "Already in your library")
                    .action("Show", ToastAction::Show);
                self.show_toast(&item_id, toast, window, cx);
                return;
            }
            Err(error) => {
                let name = path.file_name().map_or_else(
                    || path.display().to_string(),
                    |name| name.to_string_lossy().into_owned(),
                );
                window.push_notification(
                    Notification::error(crate::paper_dialogs::message(&error))
                        .title(format!("Cannot add {name}")),
                    cx,
                );
                return;
            }
        };
        let id = imported.item.id.clone();
        // The import reports how it went; a late lookup event adds nothing.
        self.looking_up.remove(&id);
        let toast = match imported.identification {
            Identification::FileText | Identification::Model => {
                Toast::new(Tone::Done, "Added to library").action("Open", ToastAction::Open)
            }
            // Titles can collide, so the toast invites a look.
            Identification::TitleSearch => Toast::new(Tone::Done, "Added by matching its title")
                .action("Show", ToastAction::Show),
            Identification::NotFound => Toast::new(Tone::Warning, "Could not identify the PDF")
                .action("Add DOI\u{2026}", ToastAction::AddDoi),
            Identification::Failed { message } => {
                Toast::new(Tone::Error, "Could not identify the PDF")
                    .detail(message)
                    .action("Retry", ToastAction::RetryLookup)
            }
        };
        self.show_toast(&id, toast, window, cx);
        if select && self.front.is_none() {
            self.reveal(&id, cx);
        }
    }

    /// Asks for PDFs and adds a paper for each.
    pub fn choose_pdfs_to_import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Import".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            _ = this.update_in(cx, |this, window, cx| {
                this.bring_to_front(None, cx);
                this.import_pdfs(paths, window, cx)
            });
        })
        .detach();
    }

    /// Asks for PDFs and opens each in a tab.
    pub fn choose_pdfs_to_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Open".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            _ = this.update_in(cx, |this, window, cx| this.open_pdfs(paths, window, cx));
        })
        .detach();
    }

    /// Opens each PDF in a tab, as Preview would, with every reader
    /// feature. A file the library has opens its paper. Any other file is
    /// kept as a document named after its title or file name, with a
    /// toast that offers to rename it; nothing is looked up, so an
    /// unpublished PDF never reads "Not identified".
    pub fn open_pdfs(&mut self, paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        for path in paths.into_iter().filter(|path| is_pdf(path)) {
            let path = std::path::absolute(&path).unwrap_or(path);
            let open = self
                .live_files
                .iter()
                .find(|(_, (source, _))| *source == path)
                .map(|(id, _)| id.clone());
            if let Some(id) = open
                && self.show_open(&id, OpenIn::Tab, cx)
            {
                continue;
            }
            let engine = self.engine.clone();
            cx.spawn_in(window, async move |this, cx| {
                let file = path.display().to_string();
                let (stamp, opened) = cx
                    .background_executor()
                    .spawn(async move {
                        (
                            Revision::stamp(Path::new(&file)),
                            engine.open_pdf(&file).await,
                        )
                    })
                    .await;
                _ = this.update_in(cx, |this, window, cx| {
                    // A document's tab follows its original from the library
                    // copy; see `watch_document`.
                    if let Ok(result) = &opened
                        && result.item.kind != ItemKind::Document
                    {
                        this.watch_pdf(result.item.id.clone(), path.clone(), stamp, cx);
                    }
                    this.pdf_opened(&path, opened, window, cx)
                });
            })
            .detach();
        }
    }

    fn watch_pdf(
        &mut self,
        id: String,
        path: PathBuf,
        mut last: Option<(std::time::SystemTime, u64)>,
        cx: &mut Context<Self>,
    ) {
        let Some(pdf) = self.pdf.clone() else { return };
        let source = path.clone();
        let item = id.clone();
        let task = cx.spawn(async move |this, cx| {
            loop {
                // Poll the path, not an open file handle: Typst can rename a
                // new file over the old one. Unchanged files cost one stat.
                cx.background_executor()
                    .timer(Duration::from_millis(400))
                    .await;
                let (path, pdf) = (source.clone(), pdf.clone());
                let (stamp, revision) = cx
                    .background_executor()
                    .spawn(async move {
                        let stamp = Revision::stamp(&path);
                        if stamp == last || stamp.is_none() {
                            return (stamp, None);
                        }
                        let revision = Revision::read(&path, pdf);
                        if Revision::stamp(&path) != stamp {
                            return (last, None);
                        }
                        (stamp, revision)
                    })
                    .await;
                last = stamp;
                let Some(revision) = revision else { continue };
                if this
                    .update(cx, |workspace, cx| {
                        workspace.show_revision(&item, revision, cx)
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        self.live_files.insert(id, (path, task));
    }

    /// Keeps a document's library copy, and the tab that shows it, in step
    /// with the original as it is compiled again. Each check costs the
    /// engine one look at the original; see `Engine::refresh_documents`.
    /// The tab also takes a copy that a check from elsewhere refreshed.
    fn watch_document(
        &mut self,
        item: String,
        attachment: String,
        copy: PathBuf,
        original: PathBuf,
        cx: &mut Context<Self>,
    ) {
        let Some(pdf) = self.pdf.clone() else { return };
        let engine = self.engine.clone();
        let mut shown = Revision::stamp(&copy);
        let id = item.clone();
        let task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(400))
                    .await;
                let (engine, pdf, copy, checked) = (
                    engine.clone(),
                    pdf.clone(),
                    copy.clone(),
                    attachment.clone(),
                );
                let (refreshed, stamp, revision) = cx
                    .background_executor()
                    .spawn(async move {
                        let refreshed = engine.refresh_document(&checked).await;
                        let stamp = Revision::stamp(&copy);
                        let revision = (stamp != shown)
                            .then(|| Revision::read(&copy, pdf))
                            .flatten();
                        (refreshed, stamp, revision)
                    })
                    .await;
                let shows = this.update(cx, |workspace, cx| {
                    workspace.copy_refreshed(&attachment, refreshed, cx);
                    let Some(revision) = revision else {
                        return false;
                    };
                    workspace.show_revision(&id, revision, cx);
                    true
                });
                match shows {
                    Ok(true) => shown = stamp,
                    Ok(false) => {}
                    Err(_) => break,
                }
            }
        });
        self.live_files.insert(item, (original, task));
    }

    /// Replaces the paper's readers with ones that show `revision` at the
    /// same place.
    fn show_revision(&mut self, item: &str, revision: Revision, cx: &mut Context<Self>) {
        let mut shown = Vec::new();
        for reader in self.tabs.iter_mut().flat_map(ReaderTab::panes_mut) {
            if reader.read(cx).item_id == item {
                let revision = revision.clone();
                *reader = reader.update(cx, |old, cx| cx.new(|cx| old.revised(revision, cx)));
                shown.push(reader.clone());
            }
        }
        for reader in shown {
            self.follow_reader(&reader, cx);
        }
        cx.notify();
    }

    /// Checks every document's original, as at launch and when the window
    /// comes to the front, so cards show the latest builds.
    fn refresh_documents(&mut self, cx: &mut Context<Self>) {
        let engine = self.engine.clone();
        cx.spawn(async move |this, cx| {
            let refreshed = cx
                .background_executor()
                .spawn(async move { engine.refresh_documents().await })
                .await;
            _ = this.update(cx, |this, cx| match refreshed {
                Ok(ids) => {
                    for id in ids {
                        this.copy_refreshed(&id, Ok(true), cx);
                    }
                }
                Err(error) => eprintln!("paper-app: cannot check the documents: {error}"),
            });
        })
        .detach();
    }

    /// A copy that took new bytes needs a new card picture.
    fn copy_refreshed(
        &mut self,
        attachment: &str,
        refreshed: Result<bool, PaperError>,
        cx: &mut Context<Self>,
    ) {
        match refreshed {
            Ok(true) => self
                .previews
                .update(cx, |previews, cx| previews.forget(attachment, cx)),
            Ok(false) => {}
            Err(error) => eprintln!("paper-app: cannot refresh the copy of {attachment}: {error}"),
        }
    }

    fn pdf_opened(
        &mut self,
        path: &Path,
        opened: Result<paper_engine::OpenedPdf, PaperError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let opened = match opened {
            Ok(opened) => opened,
            Err(error) => {
                let name = path.file_name().map_or_else(
                    || path.display().to_string(),
                    |name| name.to_string_lossy().into_owned(),
                );
                window.push_notification(
                    Notification::error(crate::paper_dialogs::message(&error))
                        .title(format!("Cannot open {name}")),
                    cx,
                );
                return;
            }
        };
        if opened.changed
            && let Some(pdf) = &opened.item.pdf_id
        {
            self.copy_refreshed(pdf, Ok(true), cx);
        }
        if opened.added {
            let toast = Toast::new(Tone::Done, "Added as a document")
                .action("Rename\u{2026}", ToastAction::Rename);
            self.show_toast(&opened.item.id, toast, window, cx);
        }
        self.open_item(&opened.item, OpenIn::Tab, cx);
    }

    /// Keeps a PDF Paper could not identify as a document, so it
    /// no longer asks for a DOI.
    pub fn keep_as_document(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let patch = MetadataPatch {
            kind: Some(ItemKind::Document),
            ..MetadataPatch::default()
        };
        if let Err(error) = self.engine.update_metadata(id, &patch) {
            eprintln!("paper-app: cannot keep {id} as a document: {error}");
            return;
        }
        // The toast that said Paper could not identify it says so no more.
        if self.toasts.contains_key(id) {
            let toast = Toast::new(Tone::Done, "Kept as a document");
            self.show_toast(id, toast, window, cx);
        }
    }

    /// Asks for the paper's new title.
    pub fn rename(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        crate::paper_dialogs::rename(self.engine.clone(), id.to_string(), window, cx);
    }

    /// Opens the form for a document: any PDF the user keeps, with no DOI.
    /// The new paper is selected, and gets the PDF if one was picked.
    pub fn new_paper(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        crate::paper_dialogs::new_paper(
            self.engine.clone(),
            window,
            cx,
            move |id, pdf, window, cx| {
                _ = this.update(cx, |this, cx| {
                    this.reveal(&id, cx);
                    if let Some(pdf) = pdf {
                        this.attach_file(&id, pdf, window, cx);
                    }
                });
            },
        );
    }

    /// Asks for a PDF and attaches it to the paper.
    pub fn attach_pdf(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Attach".into()),
        });
        let id = id.to_string();
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            _ = this.update_in(cx, |this, window, cx| {
                this.attach_file(&id, path, window, cx)
            });
        })
        .detach();
    }

    /// Copies the PDF into the library and attaches it to the paper. The
    /// original stays where it was.
    fn attach_file(
        &mut self,
        id: &str,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (engine, id) = (self.engine.clone(), id.to_string());
        cx.spawn_in(window, async move |this, cx| {
            let attached = cx
                .background_executor()
                .spawn({
                    let id = id.clone();
                    async move { engine.attach_file(&id, &path.display().to_string()).await }
                })
                .await;
            _ = this.update_in(cx, |this, window, cx| {
                let toast = match attached {
                    Ok(_) => {
                        this.pdf_searches.remove(&id);
                        Toast::new(Tone::Done, "PDF attached").action("Open", ToastAction::Open)
                    }
                    Err(PaperError::NotPdf { .. }) => {
                        Toast::new(Tone::Error, "That file is not a PDF")
                    }
                    Err(error) => Toast::new(Tone::Error, "Cannot attach the PDF")
                        .detail(crate::paper_dialogs::message(&error)),
                };
                this.show_toast(&id, toast, window, cx);
            });
        })
        .detach();
    }

    /// A PDF dropped on the inspector's PDF section attaches to its paper.
    pub fn attach_dropped(
        &mut self,
        id: &str,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(path) = paths.paths().iter().find(|path| is_pdf(path)) {
            self.attach_file(id, path.clone(), window, cx);
        }
    }

    /// PDFs dropped on a paper: one PDF on a paper without one attaches to
    /// it; anything else adds papers, as a drop on the library does.
    fn drop_on_paper(
        &mut self,
        id: &str,
        paths: &ExternalPaths,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let has_pdf = self.items.iter().any(|item| item.id == id && item.has_pdf);
        match paths.paths() {
            [path] if !has_pdf && is_pdf(path) => self.attach_file(id, path.clone(), window, cx),
            _ => self.import(paths, window, cx),
        }
    }

    /// Searches the open access sources for the paper's PDF again. The
    /// engine's events report the search.
    pub fn find_pdf(&mut self, id: &str, cx: &mut Context<Self>) {
        let (engine, id) = (self.engine.clone(), id.to_string());
        cx.background_executor()
            .spawn(async move {
                if let Err(error) = engine.find_pdf(&id).await {
                    eprintln!("paper-app: no PDF for {id}: {error}");
                }
            })
            .detach();
    }

    /// Looks the paper up again by its DOI or arXiv ID, or works out again
    /// which paper its PDF is when it has neither. Every field gets what the
    /// lookup returns.
    pub fn retry_lookup(&mut self, id: &str, cx: &mut Context<Self>) {
        self.retrying.insert(id.to_string());
        let (engine, id) = (self.engine.clone(), id.to_string());
        cx.background_executor()
            .spawn(async move {
                if let Err(error) = engine.retry_lookup(&id).await {
                    eprintln!("paper-app: cannot look up {id} again: {error}");
                }
            })
            .detach();
    }

    /// Asks for the paper's DOI or arXiv ID, then looks the paper up by it.
    pub fn ask_doi(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (this, id) = (cx.entity().downgrade(), id.to_string());
        crate::paper_dialogs::ask_doi(self.engine.clone(), id.clone(), window, cx, move |_, cx| {
            _ = this.update(cx, |this, cx| this.retry_lookup(&id, cx));
        });
    }

    pub fn run_toast_action(
        &mut self,
        id: &str,
        action: ToastAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            ToastAction::Open => self.show_item(id, cx),
            ToastAction::Show => self.reveal(id, cx),
            ToastAction::AttachPdf => self.attach_pdf(id, window, cx),
            ToastAction::FindPdf => self.find_pdf(id, cx),
            ToastAction::RetryLookup => self.retry_lookup(id, cx),
            ToastAction::AddDoi => self.ask_doi(id, window, cx),
            ToastAction::Rename => self.rename(id, window, cx),
        }
    }

    /// Follows the engine's lookups and PDF searches in the papers' toasts
    /// and in the inspector.
    fn follow_progress(
        &mut self,
        event: &EngineEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (id, toast) = match event {
            EngineEvent::Lookup(id, LookupStatus::Pending) => {
                self.looking_up.insert(id.clone());
                (id, Toast::new(Tone::Working(None), "Looking up paper"))
            }
            EngineEvent::Lookup(id, status) => {
                let retried = self.retrying.remove(id);
                // An import reports its own result.
                if !self.looking_up.remove(id) {
                    return;
                }
                let toast = match status {
                    // The PDF search that starts next takes the toast over.
                    LookupStatus::Done => {
                        let toast = Toast::new(
                            Tone::Done,
                            if retried {
                                "Details updated"
                            } else {
                                "Added to library"
                            },
                        );
                        if self.engine.item_detail(id).is_ok_and(|detail| {
                            detail
                                .attachments
                                .iter()
                                .any(|a| a.mime == "application/pdf")
                        }) {
                            toast.action("Open", ToastAction::Open)
                        } else {
                            toast
                        }
                    }
                    _ if self.has_identifier(id) => Toast::new(Tone::Error, "Lookup failed")
                        .action("Retry", ToastAction::RetryLookup),
                    _ => Toast::new(Tone::Warning, "Could not identify the PDF")
                        .action("Add DOI\u{2026}", ToastAction::AddDoi),
                };
                (id, toast)
            }
            EngineEvent::Pdf(id, status) => {
                let toast = match status {
                    PdfStatus::Searching => {
                        self.pdf_searches
                            .insert(id.clone(), PdfSearch::Running(None));
                        Toast::new(Tone::Working(None), "Finding PDF")
                    }
                    PdfStatus::Found => {
                        self.pdf_searches.remove(id);
                        Toast::new(Tone::Done, "PDF downloaded").action("Open", ToastAction::Open)
                    }
                    PdfStatus::NotFound => {
                        self.pdf_searches.insert(id.clone(), PdfSearch::NotFound);
                        Toast::new(Tone::Warning, "No open access PDF")
                            .action("Attach\u{2026}", ToastAction::AttachPdf)
                    }
                    PdfStatus::Failed => {
                        self.pdf_searches.insert(id.clone(), PdfSearch::Failed);
                        Toast::new(Tone::Error, "PDF download failed")
                            .action("Retry", ToastAction::FindPdf)
                    }
                };
                (id, toast)
            }
            EngineEvent::PdfStep(id, step) => {
                // A step that arrives after the search ended is stale.
                let Some(PdfSearch::Running(current)) = self.pdf_searches.get_mut(id) else {
                    return;
                };
                *current = Some(step.clone());
                let (message, detail, share) = PdfSearch::describe(Some(step));
                let mut toast = Toast::new(Tone::Working(share), message);
                toast.detail = detail.map(Into::into);
                (id, toast)
            }
            _ => return,
        };
        self.show_toast(&id.clone(), toast, window, cx);
    }

    /// Whether the paper has a DOI or arXiv ID to look it up and search by.
    fn has_identifier(&self, id: &str) -> bool {
        self.engine
            .item_detail(id)
            .is_ok_and(|detail| detail.fields.doi.is_some() || detail.fields.arxiv_id.is_some())
    }

    /// Shows the toast of the paper, or changes the one it has in place.
    fn show_toast(&mut self, id: &str, toast: Toast, window: &mut Window, cx: &mut Context<Self>) {
        let subject: SharedString = self
            .items
            .iter()
            .find(|item| item.id == id)
            .map(|item| item.title.clone())
            .or_else(|| {
                self.engine
                    .item_detail(id)
                    .ok()
                    .map(|detail| detail.fields.title)
            })
            .unwrap_or_default()
            .into();
        if let Some(view) = self.toasts.get(id) {
            view.update(cx, |view, cx| view.set(subject, toast, window, cx));
            return;
        }
        let workspace = cx.entity().downgrade();
        let view = cx.new(|_| {
            PaperToast::new(
                id.to_string(),
                subject.clone(),
                toast.clone(),
                workspace.clone(),
            )
        });
        view.update(cx, |view, cx| view.set(subject, toast, window, cx));
        self.toasts.insert(id.to_string(), view.clone());
        let (key, shown) = (id.to_string(), view.downgrade());
        window.push_notification(
            Notification::new()
                .id1::<PaperToast>(id.to_string())
                // As in the Swift app: clear of the inspector's title, and
                // apart from the app's other notifications.
                .placement(Anchor::BottomRight)
                .autohide(false)
                .content(move |_, _, _| view.clone().into_any_element())
                .on_close(move |_, cx| {
                    _ = workspace.update(cx, |this, _| {
                        // Only when no newer toast of the paper took its place.
                        if this
                            .toasts
                            .get(&key)
                            .is_some_and(|view| view.entity_id() == shown.entity_id())
                        {
                            this.toasts.remove(&key);
                        }
                    });
                }),
            cx,
        );
    }

    pub fn forget_toast(&mut self, id: &str) {
        self.toasts.remove(id);
    }

    /// Closes the toasts of papers that are gone, such as the row an import
    /// added for a paper the library had.
    fn close_stale_toasts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let stale: Vec<String> = self
            .toasts
            .keys()
            .filter(|id| self.engine.item_detail(id).is_err())
            .cloned()
            .collect();
        for id in stale {
            self.toasts.remove(&id);
            self.looking_up.remove(&id);
            window.remove_notification1::<PaperToast>(id, cx);
        }
    }

    /// What the library says when it has no papers to show.
    fn empty_message(&self) -> String {
        let text = self.query.text.trim();
        if !text.is_empty() {
            format!("No papers match \u{201c}{text}\u{201d}.")
        } else if self.query.scope == Scope::All {
            "No papers yet. Drop a PDF on the window to add one.".to_string()
        } else {
            "No papers here.".to_string()
        }
    }

    fn set_scope(&mut self, scope: Scope, cx: &mut Context<Self>) {
        self.query.scope = scope;
        self.show_new_items(cx);
    }

    /// Lists the items for the query again, from the top.
    fn show_new_items(&mut self, cx: &mut Context<Self>) {
        self.reload(&[EngineEvent::Items]);
        self.list_state.reset(0);
        self.selected = (!self.items.is_empty()).then_some(0);
        self.bring_to_front(None, cx);
        cx.notify();
    }

    /// The paper the inspector shows: the reader's paper while a reader tab
    /// is in front, else the selected card.
    fn inspected(&self, cx: &App) -> Option<&ItemRow> {
        match self.front_reader() {
            Some(reader) => {
                let id = &reader.read(cx).item_id;
                self.items.iter().find(|item| &item.id == id)
            }
            None => self.selected.and_then(|index| self.items.get(index)),
        }
    }

    fn inspector(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(id) = self
            .front_reader()
            .map(|reader| reader.read(cx).item_id.clone())
            .or_else(|| self.inspected(cx).map(|item| item.id.clone()))
        else {
            return div().into_any_element();
        };
        if self
            .detail
            .as_ref()
            .is_none_or(|(detail, _, _)| detail.id != id)
        {
            let Some(item) = self.target(cx) else {
                return div().into_any_element();
            };
            self.abstract_expanded = false;
            self.detail = self.engine.item_detail(&id).ok().map(|detail| {
                // The highlights and notes of its PDF, in reading order.
                let marks = detail
                    .attachments
                    .iter()
                    .find(|attachment| attachment.mime == "application/pdf")
                    .and_then(|pdf| self.engine.annotations(&pdf.id).ok())
                    .unwrap_or_default();
                (detail, item.favorite, marks)
            });
        }
        let Some((detail, favorite, marks)) = &self.detail else {
            return div().into_any_element();
        };
        let files = detail
            .attachments
            .iter()
            .find(|attachment| attachment.mime == "application/pdf")
            .and_then(|pdf| {
                let copy = self.engine.attachment_file(&pdf.id).ok()?.path;
                Some(crate::inspector::PdfFiles {
                    copy: PathBuf::from(copy),
                    original: pdf.original_path.clone().map(PathBuf::from),
                })
            });
        let copies = self.duplicate_group(&id).map_or(1, Vec::len);
        crate::inspector::inspector(
            detail,
            self.front.is_none().then_some(marks.as_slice()),
            *favorite,
            self.abstract_expanded,
            &self.collections,
            &self.tags,
            self.pdf_searches.get(&id),
            files.as_ref(),
            copies,
            cx,
        )
    }

    pub fn toggle_abstract(&mut self, cx: &mut Context<Self>) {
        self.abstract_expanded = !self.abstract_expanded;
        cx.notify();
    }

    pub fn set_favorite(&mut self, id: &str, favorite: bool, _: &mut Context<Self>) {
        // The engine's observer reloads the list when this lands.
        if let Err(error) = self.engine.set_favorite(&[id.to_string()], favorite) {
            eprintln!("paper-app: cannot change the favorite: {error}");
        }
    }

    /// Copies the paper's entry for a reference list, in APA style.
    pub fn copy_citation(&mut self, id: &str, cx: &mut Context<Self>) {
        let (engine, ids) = (self.engine.clone(), vec![id.to_string()]);
        cx.spawn(async move |_, cx| {
            let citation = cx
                .background_executor()
                .spawn(async move { engine.citation(&ids, CitationStyle::Apa).await })
                .await;
            match citation {
                Ok(citation) => {
                    cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string(citation.text)))
                }
                Err(error) => eprintln!("paper-app: cannot make the citation: {error}"),
            }
        })
        .detach();
    }

    pub fn copy_bibtex(&mut self, id: &str, cx: &mut Context<Self>) {
        match self.engine.bibtex(&[id.to_string()]) {
            Ok(bibtex) => cx.write_to_clipboard(ClipboardItem::new_string(bibtex)),
            Err(error) => eprintln!("paper-app: cannot make the BibTeX: {error}"),
        }
    }

    /// The paper the paper commands and shortcuts act on: the paper of the
    /// reader tab in front, else the selected card.
    fn target(&self, cx: &App) -> Option<ItemRow> {
        if let Some(item) = self.inspected(cx) {
            return Some(item.clone());
        }
        // A search or a scope can hide the reader's paper from the list.
        let id = self.front_reader()?.read(cx).item_id.clone();
        self.engine
            .list_items(&ItemQuery::default())
            .ok()?
            .into_iter()
            .find(|item| item.id == id)
    }

    fn with_target(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Self, ItemRow, &mut Window, &mut Context<Self>),
    ) {
        if let Some(item) = self.target(cx) {
            f(self, item, window, cx);
        }
    }

    /// The paper menu of a card or a list row. It reads the paper when it
    /// opens, so a card costs only its id each frame.
    fn paper_menu(
        &self,
        id: &str,
        cx: &mut Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
        let (workspace, id) = (cx.entity().downgrade(), id.to_string());
        move |menu, window, cx| {
            let facts = workspace.upgrade().and_then(|workspace| {
                let this = workspace.read(cx);
                let item = this.items.iter().find(|item| item.id == id)?.clone();
                Some(crate::item_menu::Facts {
                    searching: matches!(
                        this.pdf_searches.get(&item.id),
                        Some(PdfSearch::Running(_))
                    ),
                    beside: this.open_beside_label(&item.id, cx),
                    item,
                    collections: this.collections.clone(),
                    tags: this.tags.clone(),
                })
            });
            match facts {
                Some(facts) => crate::item_menu::build(menu, facts, &workspace, window, cx),
                None => menu,
            }
        }
    }

    pub fn edit_paper(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (this, paper) = (cx.entity().downgrade(), id.to_string());
        crate::paper_dialogs::edit(self.engine.clone(), id, window, cx, move |_, cx| {
            _ = this.update(cx, |this, cx| this.retry_lookup(&paper, cx));
        });
    }

    /// Asks, then deletes the paper.
    pub fn ask_delete(&mut self, item: &ItemRow, window: &mut Window, cx: &mut Context<Self>) {
        let (this, id) = (cx.entity().downgrade(), item.id.clone());
        crate::paper_dialogs::confirm_delete(
            &item.title,
            "Its highlights and note are deleted too. You can\u{2019}t undo this action.",
            window,
            cx,
            move |_, cx| {
                _ = this.update(cx, |this, cx| this.delete(&id, cx));
            },
        );
    }

    fn delete(&mut self, id: &str, cx: &mut Context<Self>) {
        // The next paper takes the selection, or the one before the last.
        // The reload that follows the delete keeps it by its id.
        if let Some(index) = self.items.iter().position(|item| item.id == id)
            && self.selected == Some(index)
        {
            self.selected = if index + 1 < self.items.len() {
                Some(index + 1)
            } else {
                index.checked_sub(1)
            };
        }
        self.close_item(id, cx);
        if let Err(error) = self.engine.delete_items(&[id.to_string()]) {
            eprintln!("paper-app: cannot delete the paper: {error}");
        }
    }

    pub fn set_read(&mut self, id: &str, read: bool) {
        if let Err(error) = self.engine.set_read(&[id.to_string()], read) {
            eprintln!("paper-app: cannot mark the paper as read: {error}");
        }
    }

    /// Shows the paper's PDF in the system's file manager: the file it was
    /// copied from while that is still there, else the library's copy. The
    /// file stays as it is.
    pub fn reveal_pdf(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(path) = self.pdf_path(id, cx) {
            cx.reveal_path(&path);
        }
    }

    /// Copies the path `reveal_pdf` shows.
    pub fn copy_pdf_path(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(path) = self.pdf_path(id, cx) {
            cx.write_to_clipboard(ClipboardItem::new_string(path.display().to_string()));
        }
    }

    /// The PDF file the user knows: the original while it exists, else the
    /// library's copy.
    fn pdf_path(&self, id: &str, cx: &App) -> Option<PathBuf> {
        let item = self
            .items
            .iter()
            .find(|item| item.id == id)
            .cloned()
            .or_else(|| self.target(cx).filter(|item| item.id == id))?;
        if let Some(original) = item.pdf_original.map(PathBuf::from)
            && original.is_file()
        {
            return Some(original);
        }
        match self.engine.attachment_file(item.pdf_id.as_deref()?) {
            Ok(file) => Some(PathBuf::from(file.path)),
            Err(error) => {
                eprintln!("paper-app: cannot find the PDF: {error}");
                None
            }
        }
    }

    /// The group of items that hold the same PDF as this one, if any.
    fn duplicate_group(&self, id: &str) -> Option<&Vec<String>> {
        self.duplicates
            .iter()
            .find(|group| group.iter().any(|other| other == id))
    }

    /// Asks, then merges the copies of one PDF, or of every PDF the library
    /// has more than once when `id` is `None`. The copy added first stays
    /// and gets the highlights, notes, tags, and collections of the others.
    pub fn ask_merge_duplicates(
        &mut self,
        id: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let groups: Vec<Vec<String>> = match id {
            Some(id) => self.duplicate_group(id).cloned().into_iter().collect(),
            None => self.duplicates.clone(),
        };
        let Some(first) = groups.first() else {
            return;
        };
        let title_of = |id: &str| {
            self.items
                .iter()
                .find(|item| item.id == id)
                .map(|item| item.title.clone())
                .or_else(|| self.engine.item_detail(id).ok().map(|d| d.fields.title))
                .unwrap_or_default()
        };
        let (title, description) = if groups.len() == 1 {
            let copies = first.len();
            (
                format!(
                    "Merge {copies} copies of \u{201c}{}\u{201d}?",
                    title_of(&first[0])
                ),
                if copies == 2 {
                    "Paper keeps the copy added first and moves the highlights, note, tags, \
                     and collections of the other copy to it. The other copy is then \
                     removed from the library. No PDF file is deleted."
                        .to_string()
                } else {
                    format!(
                        "Paper keeps the copy added first and moves the highlights, notes, \
                         tags, and collections of the other {} copies to it. They are then \
                         removed from the library. No PDF file is deleted.",
                        copies - 1
                    )
                },
            )
        } else {
            (
                format!("Merge {} duplicate PDFs?", groups.len()),
                "Each of these PDFs is in the library more than once. For each, Paper \
                 keeps the copy added first and moves the highlights, notes, tags, and \
                 collections of the others to it. The others are then removed from the \
                 library. No PDF file is deleted."
                    .to_string(),
            )
        };
        let this = cx.entity().downgrade();
        crate::paper_dialogs::confirm(
            title,
            description,
            "Merge",
            ButtonVariant::Primary,
            window,
            cx,
            move |window, cx| {
                _ = this.update(cx, |this, cx| this.merge_duplicates(&groups, window, cx));
            },
        );
    }

    fn merge_duplicates(
        &mut self,
        groups: &[Vec<String>],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for merged in groups.iter().flat_map(|group| group.iter().skip(1)) {
            self.close_item(merged, cx);
        }
        match self.engine.merge_duplicates(groups) {
            Ok(count) if count > 0 => {
                let keep = groups[0][0].clone();
                let text = if count == 1 {
                    "Merged one duplicate".to_string()
                } else {
                    format!("Merged {count} duplicates")
                };
                self.show_toast(&keep, Toast::new(Tone::Done, text), window, cx);
                if self.front.is_none() {
                    self.reveal(&keep, cx);
                }
            }
            Ok(_) => {}
            Err(error) => window.push_notification(
                Notification::error(crate::paper_dialogs::message(&error))
                    .title("Cannot merge the duplicates"),
                cx,
            ),
        }
    }

    /// Puts the paper in a collection or under a tag, or takes it out. A
    /// new collection or tag first asks for its name.
    pub fn change_membership(
        &mut self,
        id: &str,
        change: &Membership,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ids = [id.to_string()];
        let result = match change {
            Membership::Collection {
                id: collection,
                add: true,
            } => self.engine.add_to_collection(collection, &ids),
            Membership::Collection {
                id: collection,
                add: false,
            } => self.engine.remove_from_collection(collection, &ids),
            Membership::Tag { name, add } => self.set_tagged(id, name, *add),
            Membership::NewCollection | Membership::NewTag => {
                let new_tag = matches!(change, Membership::NewTag);
                let (title, placeholder) = if new_tag {
                    ("New Tag", "Tag Name")
                } else {
                    ("New Collection", "Collection Name")
                };
                let (this, id) = (cx.entity().downgrade(), id.to_string());
                crate::paper_dialogs::ask_name(
                    title,
                    placeholder,
                    window,
                    cx,
                    move |name, _, cx| {
                        _ = this.update(cx, |this, _| {
                            let result = if new_tag {
                                this.set_tagged(&id, &name, true)
                            } else {
                                this.engine
                                    .create_collection(&name, None)
                                    .and_then(|collection| {
                                        this.engine.add_to_collection(
                                            &collection,
                                            std::slice::from_ref(&id),
                                        )
                                    })
                            };
                            if let Err(error) = result {
                                eprintln!("paper-app: cannot add {name}: {error}");
                            }
                        });
                    },
                );
                Ok(())
            }
        };
        if let Err(error) = result {
            eprintln!("paper-app: cannot change the paper's collections or tags: {error}");
        }
    }

    /// Adds the tag to the paper's tags or takes it away; the engine sets
    /// all of a paper's tags at once.
    fn set_tagged(&self, id: &str, name: &str, add: bool) -> Result<(), paper_engine::PaperError> {
        let mut names: Vec<String> = self
            .engine
            .item_detail(id)?
            .tags
            .into_iter()
            .map(|tag| tag.name)
            .collect();
        let had = names.iter().any(|tag| tag.eq_ignore_ascii_case(name));
        match (add, had) {
            (true, false) => names.push(name.to_string()),
            (false, true) => names.retain(|tag| !tag.eq_ignore_ascii_case(name)),
            _ => return Ok(()),
        }
        self.engine.set_tags(id, &names)
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(show) = &self.presentation {
            // Keep even late library notifications behind the slides.
            let stage = self.render_presentation(show, window, cx);
            return div()
                .size_full()
                .child(deferred(stage).with_priority(usize::MAX));
        }
        #[cfg(feature = "bench")]
        if let Some(bench) = &self.bench {
            use crate::bench::Scroll;
            bench.on_render(window, cx);
            match bench.scroll() {
                Scroll::Library => self.list_state.scroll_by(px(30.)),
                Scroll::Reader => {
                    if let Some(reader) = self.front_reader() {
                        reader.read(cx).scroll_by(px(40.));
                    }
                }
                Scroll::None => {}
            }
        }
        self.save_panels(cx);
        self.sync_pane_focus(window, cx);
        self.release_hidden_field(window, cx);
        self.release_hidden_strip(window, cx);
        #[cfg(target_os = "macos")]
        self.quick_look
            .iter()
            .for_each(quick_look::Panel::forget_place);
        let content_width = self.content_width(window);
        let center = content_width - 2. * f32::from(metrics::LIBRARY_PADDING);
        self.layout_rows(center.max(100.));
        if std::mem::take(&mut self.reveal_selected)
            && let Some(selected) = self.selected
        {
            match self.view {
                LibraryView::Grid => self
                    .list_state
                    .scroll_to_reveal_item(selected / self.grid.columns),
                LibraryView::List => self
                    .list_scroll
                    .scroll_to_item(selected, ScrollStrategy::Nearest),
            }
        }
        let palette = self.palette.as_ref().map(|(palette, _, _)| palette.clone());
        let add_doi = self.add_doi.as_ref().map(|(popup, _, _)| popup.clone());
        let theme = cx.theme();
        let foreground = theme.foreground;
        let content = theme.background;
        let border = theme.border.opacity(0.6);
        let drop_target = theme.primary.opacity(0.08);
        let center = match self.front {
            Some(tab) => div()
                .size_full()
                .child(self.render_panes(tab, content_width, cx)),
            None if self.items.is_empty() => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(theme.muted_foreground)
                .child(self.empty_message()),
            None if self.view == LibraryView::Grid => div().size_full().child(
                list(
                    self.list_state.clone(),
                    cx.processor(|this, index, _, cx| this.render_row(index, cx)),
                )
                .size_full(),
            ),
            None => div().size_full().child(
                uniform_list(
                    "paper-list",
                    self.items.len(),
                    cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                        range.map(|index| this.render_list_row(index, cx)).collect()
                    }),
                )
                .py(metrics::GAP)
                .px(metrics::PADDING)
                .track_scroll(&self.list_scroll)
                .size_full(),
            ),
        };
        let right_visible = self.right_visible();
        let in_library = self.front.is_none() && self.focus.is_focused(window);
        // Each column runs the full height, and its top row moves the window.
        // The root is `relative`, so an overlay such as the command palette
        // can be its last child, placed with `absolute()` over the window.
        // The root paints nothing, so on macOS the window's blur shows
        // through the sidebar; each column paints its own color.
        let root = div()
            .relative()
            .size_full()
            .flex()
            .text_color(foreground)
            .text_body()
            .track_focus(&self.focus)
            .when(in_library, |root| root.key_context(LIBRARY_CONTEXT));
        #[cfg(target_os = "macos")]
        let root = root.on_action(cx.listener(Self::quick_look));
        root.on_action(cx.listener(|this, _: &SelectLeft, _, cx| this.move_selection(-1, 0, cx)))
            .on_action(cx.listener(|this, _: &SelectRight, _, cx| this.move_selection(1, 0, cx)))
            .on_action(cx.listener(|this, _: &SelectUp, _, cx| this.move_selection(0, -1, cx)))
            .on_action(cx.listener(|this, _: &SelectDown, _, cx| this.move_selection(0, 1, cx)))
            .on_action(cx.listener(Self::zoom_in))
            .on_action(cx.listener(Self::zoom_out))
            .on_action(cx.listener(Self::fit_width))
            .on_action(cx.listener(Self::present))
            .on_action(cx.listener(Self::close_front_tab))
            .on_action(cx.listener(Self::open_selected))
            .on_action(cx.listener(Self::open_selected_beside))
            .on_action(cx.listener(Self::choose_beside))
            .on_action(cx.listener(Self::split_right))
            .on_action(cx.listener(Self::switch_pane))
            .on_action(cx.listener(Self::swap_panes))
            .on_action(cx.listener(Self::separate_panes))
            .on_action(cx.listener(Self::next_tab))
            .on_action(cx.listener(Self::previous_tab))
            .on_action(cx.listener(Self::toggle_left_panel))
            .when(!in_library, |root| {
                root.on_action(cx.listener(|this, panel: &ReaderPanel, _, cx| {
                    this.show_reader_panel(*panel, cx);
                }))
            })
            .on_action(cx.listener(Self::toggle_right_panel))
            .on_action(|_: &ToggleFullScreen, window, _| window.toggle_fullscreen())
            .on_action(cx.listener(Self::find))
            .on_action(cx.listener(Self::toggle_command_palette))
            .on_action(cx.listener(Self::show_commands))
            .on_action(cx.listener(Self::add_by_doi))
            .on_action(cx.listener(Self::toggle_note_preview))
            // The paper commands, on the selected paper or the reader's.
            .on_action(cx.listener(|this, _: &EditPaper, window, cx| {
                this.with_target(window, cx, |this, item, window, cx| {
                    this.edit_paper(&item.id, window, cx)
                })
            }))
            .on_action(cx.listener(|this, _: &DeletePaper, window, cx| {
                this.with_target(window, cx, |this, item, window, cx| {
                    this.ask_delete(&item, window, cx)
                })
            }))
            .on_action(cx.listener(|this, _: &ToggleFavorite, window, cx| {
                this.with_target(window, cx, |this, item, _, cx| {
                    this.set_favorite(&item.id, !item.favorite, cx)
                })
            }))
            .on_action(cx.listener(|this, _: &ToggleRead, window, cx| {
                this.with_target(window, cx, |this, item, _, _| {
                    this.set_read(&item.id, !crate::item_menu::is_read(&item))
                })
            }))
            .on_action(cx.listener(|this, _: &CopyBibtex, window, cx| {
                this.with_target(window, cx, |this, item, _, cx| {
                    this.copy_bibtex(&item.id, cx)
                })
            }))
            .on_action(cx.listener(|this, _: &CopyDoi, window, cx| {
                this.with_target(window, cx, |_, item, _, cx| {
                    if let Some(doi) = item.doi {
                        cx.write_to_clipboard(ClipboardItem::new_string(doi));
                    }
                })
            }))
            .on_action(cx.listener(|this, _: &RevealPdf, window, cx| {
                this.with_target(window, cx, |this, item, _, cx| {
                    this.reveal_pdf(&item.id, cx)
                })
            }))
            .on_action(cx.listener(|this, _: &ExportPdf, window, cx| {
                this.with_target(window, cx, |this, item, window, cx| {
                    this.export_pdf(&item, window, cx)
                })
            }))
            .on_action(cx.listener(|this, _: &TagWithTopics, window, cx| {
                this.with_target(window, cx, |this, item, window, cx| {
                    this.tag_with_topics(vec![item.id], window, cx)
                })
            }))
            // The File menu offers these for every paper; a paper that has
            // a PDF, or nothing to look up by, ignores them.
            .on_action(cx.listener(|this, _: &FindPdf, window, cx| {
                this.with_target(window, cx, |this, item, _, cx| {
                    if !item.has_pdf && item.doi.is_some() {
                        this.find_pdf(&item.id, cx)
                    }
                })
            }))
            .on_action(cx.listener(|this, _: &AttachPdf, window, cx| {
                this.with_target(window, cx, |this, item, window, cx| {
                    if !item.has_pdf {
                        this.attach_pdf(&item.id, window, cx)
                    }
                })
            }))
            .on_action(cx.listener(|this, _: &RetryLookup, window, cx| {
                this.with_target(window, cx, |this, item, _, cx| {
                    if item.doi.is_some() || crate::item_menu::can_retry(&item) {
                        this.retry_lookup(&item.id, cx)
                    }
                })
            }))
            .on_action(cx.listener(|this, _: &AddDoiToPaper, window, cx| {
                this.with_target(window, cx, |this, item, window, cx| {
                    this.ask_doi(&item.id, window, cx)
                })
            }))
            .on_action(cx.listener(|this, _: &KeepAsDocument, window, cx| {
                this.with_target(window, cx, |this, item, window, cx| {
                    if item.doi.is_none() && item.lookup_status == LookupStatus::Failed {
                        this.keep_as_document(&item.id, window, cx)
                    }
                })
            }))
            .on_action(cx.listener(|this, _: &RenamePaper, window, cx| {
                this.with_target(window, cx, |this, item, window, cx| {
                    this.rename(&item.id, window, cx)
                })
            }))
            .on_action(
                cx.listener(|this, _: &OpenPdf, window, cx| this.choose_pdfs_to_open(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ImportPdfs, window, cx| {
                this.choose_pdfs_to_import(window, cx)
            }))
            .on_action(cx.listener(|this, _: &NewPaper, window, cx| this.new_paper(window, cx)))
            .on_action(cx.listener(|this, _: &MergeDuplicates, window, cx| {
                this.ask_merge_duplicates(None, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NewCollection, window, cx| {
                this.start_naming(Naming::NewCollection { parent: None }, window, cx)
            }))
            // The reader's keys when the focus is outside the reader.
            .on_action(cx.listener(|this, _: &GoBack, _, cx| {
                this.with_front_reader(cx, |reader, cx| reader.go_back(cx))
            }))
            .on_action(cx.listener(|this, _: &GoForward, _, cx| {
                this.with_front_reader(cx, |reader, cx| reader.go_forward(cx))
            }))
            .on_action(cx.listener(|this, _: &FindNext, _, cx| {
                this.with_front_reader(cx, |reader, cx| reader.find_next(true, cx))
            }))
            .on_action(cx.listener(|this, _: &FindPrevious, _, cx| {
                this.with_front_reader(cx, |reader, cx| reader.find_next(false, cx))
            }))
            .on_action(cx.listener(|this, _: &PinBox, window, cx| {
                if let Some(reader) = this.front_reader() {
                    reader.update(cx, |reader, cx| reader.toggle_pinning(window, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &AddTextBox, window, cx| {
                if let Some(reader) = this.front_reader() {
                    reader.update(cx, |reader, cx| reader.toggle_adding_text(window, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &GoToPage, window, cx| {
                if let Some(reader) = this.front_reader() {
                    reader.update(cx, |reader, cx| reader.focus_page_field(window, cx));
                }
            }))
            .when(self.left_open, |root| root.child(self.sidebar(window, cx)))
            .child(
                div()
                    .id("center")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .bg(content)
                    .border_color(border)
                    .when(self.left_open, |center| center.border_l_1())
                    .when(right_visible, |center| center.border_r_1())
                    .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(drop_target))
                    // On the library a PDF is added and identified; on a
                    // PDF it opens beside it, as in Preview.
                    .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                        if this.front.is_some() {
                            this.open_pdfs(paths.paths().to_vec(), window, cx)
                        } else {
                            this.import(paths, window, cx)
                        }
                    }))
                    .child(self.tab_bar(!right_visible, window, cx))
                    .child(div().flex_1().min_h_0().bg(content).child(center)),
            )
            .when(right_visible, |root| root.child(self.inspector_panel(cx)))
            .when(self.left_open, |root| {
                root.child(self.panel_edge(PanelEdge::Sidebar, cx))
            })
            .when(right_visible, |root| {
                root.child(self.panel_edge(PanelEdge::Inspector, cx))
            })
            .when_some(palette, |root, palette| root.child(palette))
            .when_some(add_doi, |root, popup| root.child(popup))
    }
}

/// A sidebar row: an optional icon, then the label, cut with an ellipsis.
fn sidebar_row(
    id: ElementId,
    icon: Option<Lucide>,
    label: SharedString,
    selected: bool,
    depth: i64,
    cx: &App,
) -> Stateful<Div> {
    let raised = crate::theme::raised(cx);
    let theme = cx.theme();
    let (muted, accent_fg, hover) = (
        theme.muted_foreground,
        theme.sidebar_accent_foreground,
        theme.list_hover,
    );
    let icon_color = if selected { accent_fg } else { muted };
    div()
        .id(id)
        .role(Role::Link)
        .aria_label(label.clone())
        .h(metrics::SIDEBAR_ROW_HEIGHT)
        .mx(metrics::GAP)
        .pl(metrics::GAP + metrics::PADDING * depth as f32)
        .pr(metrics::GAP)
        .flex()
        .items_center()
        .gap(metrics::GAP)
        .rounded(metrics::RADIUS)
        .text_body()
        // The selected row is raised above the sidebar, as the tab in front
        // is above the tab bar.
        .when(selected, |row| {
            row.bg(raised).shadow_xs().text_color(accent_fg)
        })
        .when(!selected, |row| row.hover(|row| row.bg(hover)))
        .when_some(icon, |row, icon| {
            row.child(
                Icon::new(icon)
                    .size(metrics::ICON_SIZE)
                    .text_color(icon_color),
            )
        })
        // A flex item does not shrink below its text without min_w_0, so
        // the ellipsis needs this wrapper.
        .child(div().flex_1().min_w_0().truncate().child(label))
}

/// Where a save dialog starts: Documents, or else the home folder.
fn export_folder() -> PathBuf {
    directories::UserDirs::new()
        .and_then(|dirs| dirs.document_dir().map(PathBuf::from))
        .or_else(|| directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf()))
        .unwrap_or_default()
}

/// What an exported copy holds, for its notification.
fn exported_message(file: &str, exported: ExportedPdf) -> String {
    let count = |count: u32, one: &str, many: &str| match count {
        0 => None,
        1 => Some(format!("1 {one}")),
        count => Some(format!("{count} {many}")),
    };
    let held: Vec<String> = [
        count(exported.highlights, "highlight", "highlights"),
        count(exported.notes, "note", "notes"),
        count(exported.text_boxes, "text box", "text boxes"),
    ]
    .into_iter()
    .flatten()
    .collect();
    let mut message = match held.as_slice() {
        [] => format!("Exported {file} without annotations."),
        [all] => format!("Exported {file} with {all}."),
        [one, two] => format!("Exported {file} with {one} and {two}."),
        [first @ .., last] => {
            format!("Exported {file} with {}, and {last}.", first.join(", "))
        }
    };
    if let Some(left_out) = count(exported.left_out, "mark", "marks") {
        message.push_str(&format!(
            " Left out {left_out} on pages the PDF no longer has."
        ));
    }
    message
}

/// The small heading over a group of sidebar rows. A button it holds, such
/// as the one that adds a collection, sits at its end.
fn group_label(label: &'static str, cx: &App) -> Div {
    crate::theme::section_header(label, cx)
        .h(px(32.))
        .pt(metrics::INSET)
        .pl(metrics::PADDING)
        .pr(metrics::INSET)
        .flex()
        .items_center()
        .justify_between()
}

/// The number of papers at the end of a sidebar row.
fn count_label(count: usize, color: Hsla) -> Div {
    div()
        .flex_none()
        .text_small()
        .text_color(color)
        .child(count.to_string())
}

/// The same number as a tinted pill, for papers that need the user.
fn count_badge(count: usize, color: Hsla) -> Div {
    count_label(count, color)
        .h(metrics::SMALL_LINE)
        .min_w(metrics::CHIP_HEIGHT)
        .px(metrics::SNUG)
        // The digits end where the other rows' counts do.
        .mr(-metrics::SNUG)
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(color.opacity(0.16))
        .font_weight(FontWeight::MEDIUM)
}

/// A name field in the place of a sidebar row: the row's icon, then the
/// field, its text where the row's label is.
fn name_field_row(input: &Entity<InputState>, icon: Lucide, depth: i64, cx: &App) -> Div {
    div()
        .h(metrics::SIDEBAR_ROW_HEIGHT)
        .mx(metrics::GAP)
        .pl(metrics::GAP + metrics::PADDING * depth as f32)
        .flex()
        .items_center()
        .child(
            Icon::new(icon)
                .size(metrics::ICON_SIZE)
                .text_color(cx.theme().muted_foreground),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                // The row's gap less the field's own padding and border, so
                // the text stays where the label was.
                .ml(metrics::GAP - metrics::NAME_FIELD_INSET)
                .child(
                    Input::new(input)
                        .small()
                        .px(metrics::NAME_FIELD_INSET - px(1.)),
                ),
        )
}

/// How much of a tag's color its chip has under the pointer.
const TAG_HOVER_TINT: f32 = 0.32;
/// What a tag's name field says while it is empty.
const TAG_NAME_PLACEHOLDER: &str = "Tag Name";

/// What a tag's chip says: the name, cut with an ellipsis, then its number of
/// papers.
fn tag_label(name: SharedString, count: usize) -> Div {
    div()
        .min_w_0()
        .flex()
        .items_center()
        .gap(metrics::SNUG)
        .child(div().min_w_0().truncate().child(name))
        .child(div().flex_none().opacity(0.85).child(count.to_string()))
}

/// A tag in the sidebar: `label` on a tint of the tag's color. The tag the
/// library shows trades the colors of text and chip.
fn tag_chip(label: Div, color: Hsla, selected: bool, cx: &App) -> Div {
    let surface = crate::theme::chip_surface(cx);
    let tint = |amount| surface.blend(color.opacity(amount));
    let chip = tint(crate::theme::CHIP_TINT);
    let strong = crate::theme::chip_text(color, chip, cx);
    let (chip, text, border) = if selected {
        (strong, surface, transparent_black())
    } else {
        (chip, strong, crate::theme::chip_border(color, cx))
    };
    div()
        .max_w_full()
        .h(metrics::CHIP_HEIGHT)
        // The gap less the border.
        .px(metrics::GAP - px(1.))
        .flex()
        .items_center()
        .rounded_full()
        .border_1()
        .border_color(border)
        .text_small()
        .bg(chip)
        .when(!selected, |chip| {
            chip.hover(|chip| chip.bg(tint(TAG_HOVER_TINT)))
        })
        .text_color(text)
        .child(label)
}

/// A name field in a tag's chip. The chip is as wide as the name typed so far
/// needs, so the chips around it stay where they are. The field itself is
/// `width` wide, the most a chip has room for, and scrolls only past that.
fn tag_name_field(
    input: &Entity<InputState>,
    count: usize,
    color: Hsla,
    width: Pixels,
    cx: &App,
) -> Div {
    let mut typed = input.read(cx).value();
    if typed.is_empty() {
        typed = TAG_NAME_PLACEHOLDER.into();
    }
    let field = Input::new(input)
        .appearance(false)
        .small()
        .p_0()
        .h_full()
        .w(width)
        .text_small();
    tag_chip(tag_label(typed, count).invisible(), color, false, cx)
        .relative()
        .border_color(cx.theme().ring)
        .child(
            div()
                .absolute()
                // From inside the border, so the text stays where the label
                // was.
                .top(px(-1.))
                .bottom(px(-1.))
                .left(metrics::GAP - px(1.))
                .right(metrics::GAP - px(1.))
                .overflow_hidden()
                .child(field),
        )
}

/// Where the last collection in `parent` ends, as an index into the tree,
/// and the depth of the collections in it.
fn subtree_end(collections: &[CollectionNode], parent: &str) -> Option<(usize, i64)> {
    let start = collections.iter().position(|node| node.id == parent)?;
    let depth = collections[start].depth;
    let end = collections[start + 1..]
        .iter()
        .position(|node| node.depth <= depth)
        .map_or(collections.len(), |offset| start + 1 + offset);
    Some((end, depth + 1))
}

/// Whether the collection `id` is inside `ancestor`, at any depth.
fn is_inside(collections: &[CollectionNode], id: &str, ancestor: &str) -> bool {
    let mut parent = collections
        .iter()
        .find(|node| node.id == id)
        .and_then(|node| node.parent_id.as_deref());
    while let Some(current) = parent {
        if current == ancestor {
            return true;
        }
        parent = collections
            .iter()
            .find(|node| node.id == current)
            .and_then(|node| node.parent_id.as_deref());
    }
    false
}

/// What Tag with Topics did, as the Swift app said it: the tags one paper
/// got, or how many tags how many papers got.
fn topics_message(tagged: &[paper_engine::TopicTags], asked: usize) -> String {
    if asked == 1 {
        return match tagged.first() {
            Some(paper) => format!("Tagged {}.", and_list(&paper.tags)),
            None => "No new topics.".to_string(),
        };
    }
    let tags: usize = tagged.iter().map(|paper| paper.tags.len()).sum();
    match tags {
        0 => format!("No new topics for {asked} papers."),
        1 => format!("Added 1 tag to 1 of {asked} papers."),
        tags => format!("Added {tags} tags to {} of {asked} papers.", tagged.len()),
    }
}

/// "A", "A and B", or "A, B, and C".
fn and_list(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [first, second] => format!("{first} and {second}"),
        [rest @ .., last] => format!("{}, and {last}", rest.join(", ")),
    }
}

/// What a sidebar panel says when it has nothing to list.
fn empty_note(text: &'static str, cx: &App) -> AnyElement {
    div()
        .px(metrics::PADDING)
        .text_small()
        .text_color(cx.theme().muted_foreground)
        .child(text)
        .into_any_element()
}

/// Saves the window's own frame as a PNG after it has settled, then quits.
#[cfg(feature = "capture")]
fn capture_after_first_frames(path: PathBuf, window: &mut Window, cx: &mut Context<Workspace>) {
    cx.spawn_in(window, async move |_, cx| {
        cx.background_executor()
            .timer(Duration::from_millis(1500))
            .await;
        let _ = cx.update(|window, cx| {
            match window.render_to_image() {
                Ok(image) => match image.save(&path) {
                    Ok(()) => eprintln!("saved {}", path.display()),
                    Err(error) => eprintln!("cannot save {}: {error}", path.display()),
                },
                Err(error) => eprintln!("cannot render the window: {error}"),
            }
            cx.quit();
        });
    })
    .detach();
}

#[cfg(not(feature = "capture"))]
fn capture_after_first_frames(_: PathBuf, _: &mut Window, _: &mut Context<Workspace>) {
    eprintln!("--capture needs `--features capture`");
    let _ = Duration::ZERO;
}

#[cfg(test)]
mod tests {
    use super::ReaderPanel;

    #[test]
    fn only_contents_falls_back_to_pages_without_an_outline() {
        let preference = ReaderPanel::Contents;
        assert_eq!(preference.shown(true), ReaderPanel::Pages);
        assert_eq!(preference.shown(false), ReaderPanel::Contents);
        for panel in ReaderPanel::ALL {
            if panel != preference {
                assert_eq!(panel.shown(true), panel);
            }
        }
    }
}
