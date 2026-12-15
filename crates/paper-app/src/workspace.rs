//! The main window: title bar with tabs, sidebar, the center (the paper
//! cards in justified rows, or a reader tab), and the inspector.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Icon, IconName, Sizable as _, TitleBar};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use paper_engine::{
    CollectionNode, Engine, ItemDetail, ItemQuery, ItemRow, ReaderTabs, Scope, Tag,
};
use paper_pdf::Pdf;

use crate::cards::{self, layout};
use crate::events::{ChannelObserver, EngineEvent};
use crate::palette::{COMMAND_PREFIX, CommandPalette, PaletteContext, PaletteEvent};
use crate::previews::Previews;
use crate::reader::{FindNext, FindPrevious, GoBack, GoForward, GoToPage, Reader};
use crate::theme::metrics;
use crate::works::OpenItem;
use crate::{
    CloseTab, Find, FitWidth, NextTab, OpenSelected, PreviousTab, ShowCommands,
    ToggleCommandPalette, ZoomIn, ZoomOut,
};

pub struct Workspace {
    engine: Arc<Engine>,
    pdf: Option<Pdf>,
    previews: Entity<Previews>,
    /// The previews' shapes version the rows were made with.
    rows_shapes: u64,
    /// What the library shows: the sidebar's scope and the search text.
    query: ItemQuery,
    search: Entity<InputState>,
    items: Vec<ItemRow>,
    collections: Vec<CollectionNode>,
    tags: Vec<Tag>,
    rows: Vec<layout::Row>,
    /// The center width the rows were made for.
    rows_width: f32,
    list_state: ListState,
    selected: Option<usize>,
    /// The open reader tabs, in tab order.
    readers: Vec<Entity<Reader>>,
    /// The reader tab in front, or `None` for the library.
    front: Option<usize>,
    focus: FocusHandle,
    /// The inspector's paper, read once per paper and engine change instead
    /// of on each frame.
    detail: Option<ItemDetail>,
    abstract_expanded: bool,
    /// The open command palette, and what had focus before it opened.
    palette: Option<(Entity<CommandPalette>, Option<FocusHandle>, Subscription)>,
    /// Scroll the library to the selected card on the next frame.
    reveal_selected: bool,
    _search_changed: Subscription,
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
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let (sender, receiver) = async_channel::unbounded();
        engine.set_observer(Arc::new(ChannelObserver(sender)));
        let events = cx.spawn(async move |this, cx| {
            while let Ok(first) = receiver.recv().await {
                let mut events = vec![first];
                while let Ok(event) = receiver.try_recv() {
                    events.push(event);
                }
                if this
                    .update(cx, |this, cx| {
                        this.reload(&events);
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        if let Some(path) = launch.capture {
            capture_after_first_frames(path, window, cx);
        }
        #[cfg(feature = "bench")]
        let bench = launch
            .bench
            .map(|options| crate::bench::Bench::start(options, launch.started, cx));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let previews = cx.new(|cx| Previews::new(engine.clone(), pdf.clone(), cx));
        cx.observe(&previews, |_, _, cx| cx.notify()).detach();
        let works = crate::works::works(cx);
        cx.observe(&works, |_, _, cx| cx.notify()).detach();
        cx.subscribe_in(&works, window, |this, _, event: &OpenItem, window, cx| {
            this.show_item(&event.0, window, cx)
        })
        .detach();
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        let search_changed = cx.subscribe(&search, |this, search, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.query.text = search.read(cx).value().to_string();
                this.show_new_items(cx);
            }
        });
        let mut workspace = Self {
            engine,
            pdf,
            previews,
            rows_shapes: 0,
            query: ItemQuery::default(),
            search,
            items: Vec::new(),
            collections: Vec::new(),
            tags: Vec::new(),
            rows: Vec::new(),
            rows_width: 0.,
            list_state: ListState::new(0, ListAlignment::Top, px(400.)),
            selected: Some(0),
            readers: Vec::new(),
            front: None,
            focus,
            detail: None,
            abstract_expanded: false,
            palette: None,
            reveal_selected: false,
            _search_changed: search_changed,
            // Quitting closes no tab, so the front reader's page is saved
            // here too.
            _save_on_quit: cx.on_app_quit(|this: &mut Self, cx| {
                this.save_reading_position(cx);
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
        workspace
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

    /// Makes the rows again when the center's width changed.
    fn layout_rows(&mut self, width: f32, cx: &App) {
        let previews = self.previews.read(cx);
        if (width - self.rows_width).abs() < 0.5 && previews.shapes_version == self.rows_shapes {
            return;
        }
        self.rows_shapes = previews.shapes_version;
        let scroll_top = self.list_state.logical_scroll_top();
        let top = self
            .rows
            .get(scroll_top.item_ix)
            .map(|row| (row.cards.start, scroll_top.offset_in_item));
        let shapes: Vec<f32> = self
            .items
            .iter()
            .map(|item| cards::shape(item, previews))
            .collect();
        self.rows = layout::justify(
            &shapes,
            width,
            metrics::CARD_TARGET_HEIGHT,
            metrics::CARD_GAP,
        );
        self.rows_width = width;
        self.list_state.reset(self.rows.len());
        // `reset` forgets the scroll position. Keep the card at the top of
        // the screen at the top.
        if let Some((card, offset)) = top
            && let Some(row) = self.rows.iter().position(|row| row.cards.contains(&card))
        {
            self.list_state.scroll_to(ListOffset {
                item_ix: row,
                offset_in_item: offset,
            });
        }
    }

    /// Opens the paper's PDF in a reader tab, or brings its tab to the front.
    fn open(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(item) = self.items.get(index).cloned() {
            self.open_item(&item, cx);
        }
    }

    /// Opens any paper of the library, also one the library does not list now.
    fn open_item(&mut self, item: &ItemRow, cx: &mut Context<Self>) {
        if let Some(tab) = self
            .readers
            .iter()
            .position(|reader| reader.read(cx).item_id == item.id)
        {
            self.bring_to_front(Some(tab), cx);
            return;
        }
        let Some(file) = item
            .pdf_id
            .as_deref()
            .and_then(|id| self.engine.attachment_file(id).ok())
        else {
            return;
        };
        let start = file
            .last_page
            .map(|page| (page.max(0) as usize, file.last_zoom.unwrap_or(0.) as f32));
        let (pdf, engine) = (self.pdf.clone(), self.engine.clone());
        let (item_id, title) = (item.id.clone(), SharedString::from(item.title.clone()));
        let reader =
            cx.new(|cx| Reader::new(pdf, engine, item_id, file.id, title, file.path, start, cx));
        // The sidebar shows the outline, which arrives after the PDF opens.
        cx.observe(&reader, |_, _, cx| cx.notify()).detach();
        self.readers.push(reader);
        self.bring_to_front(Some(self.readers.len() - 1), cx);
    }

    /// Opens a library item from a card: its PDF in a tab, or the paper
    /// selected in the library. A search or a list that hides it is cleared.
    fn show_item(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.items.iter().any(|item| item.id == id) {
            self.query = ItemQuery::default();
            self.search
                .update(cx, |search, cx| search.set_value("", window, cx));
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

    fn bring_to_front(&mut self, tab: Option<usize>, cx: &mut Context<Self>) {
        if tab == self.front {
            return;
        }
        self.save_reading_position(cx);
        self.front = tab;
        self.publish_tabs(cx);
        cx.notify();
    }

    fn close_tab(&mut self, tab: usize, cx: &mut Context<Self>) {
        if tab >= self.readers.len() {
            return;
        }
        let was_front = self.front == Some(tab);
        if was_front {
            self.save_reading_position(cx);
        }
        self.readers.remove(tab);
        self.front = match self.front {
            Some(front) if front == tab => tab.checked_sub(1).or(if self.readers.is_empty() {
                None
            } else {
                Some(0)
            }),
            Some(front) if front > tab => Some(front - 1),
            front => front,
        };
        self.publish_tabs(cx);
        cx.notify();
    }

    fn front_reader(&self) -> Option<&Entity<Reader>> {
        self.front.and_then(|tab| self.readers.get(tab))
    }

    fn save_reading_position(&self, cx: &App) {
        if let Some(reader) = self.front_reader() {
            let reader = reader.read(cx);
            if reader.page_count() > 0 {
                let page = reader.current_page() as i32;
                let zoom = f64::from(reader.saved_zoom());
                if let Err(error) =
                    self.engine
                        .set_reading_position(&reader.attachment_id, page, zoom)
                {
                    eprintln!("paper-app: cannot save the reading position: {error}");
                }
            }
        }
    }

    /// Tells programs beside the app, such as the MCP server, what is open.
    fn publish_tabs(&self, cx: &App) {
        let ids: Vec<String> = self
            .readers
            .iter()
            .map(|reader| reader.read(cx).attachment_id.clone())
            .collect();
        let front = self.front.and_then(|tab| ids.get(tab).cloned());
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
        match self.front {
            Some(tab) => self.close_tab(tab, cx),
            None => window.remove_window(),
        }
    }

    fn open_selected(&mut self, _: &OpenSelected, _: &mut Window, cx: &mut Context<Self>) {
        if let (None, Some(selected)) = (self.front, self.selected) {
            self.open(selected, cx);
        }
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

    /// Opens the command palette, or closes it when it is open.
    pub fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_palette_with("", window, cx);
    }

    fn toggle_command_palette(
        &mut self,
        _: &ToggleCommandPalette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toggle_palette(window, cx);
    }

    fn show_commands(&mut self, _: &ShowCommands, window: &mut Window, cx: &mut Context<Self>) {
        self.toggle_palette_with(COMMAND_PREFIX, window, cx);
    }

    fn toggle_palette_with(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            self.close_palette(window, cx);
            return;
        }
        let return_focus = window.focused(cx);
        let context = PaletteContext {
            reading: self.front.is_some(),
            has_tabs: !self.readers.is_empty(),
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
            PaletteEvent::OpenPaper(item) if item.has_pdf => self.open_item(item, cx),
            PaletteEvent::OpenPaper(item) => self.reveal(&item.id, cx),
            PaletteEvent::ShowScope(scope) => self.set_scope(scope.clone(), cx),
            PaletteEvent::Run(action) => {
                // After the focus is back, so the action reaches that view.
                let action = action.boxed_clone();
                window.defer(cx, move |window, cx| window.dispatch_action(action, cx));
            }
            PaletteEvent::Dismissed => {}
        }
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
        let count = self.readers.len() + 1;
        let position = self.front.map_or(0, |tab| tab + 1);
        let next = (position + 1) % count;
        self.bring_to_front(next.checked_sub(1), cx);
    }

    fn previous_tab(&mut self, _: &PreviousTab, _: &mut Window, cx: &mut Context<Self>) {
        let count = self.readers.len() + 1;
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
        self.readers.len()
    }

    fn render_row(&mut self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.rows.get(index).cloned() else {
            return div().into_any_element();
        };
        let mut line = div()
            .flex()
            .gap(px(metrics::CARD_GAP))
            .px(metrics::PADDING)
            .pb(metrics::ROW_GAP)
            // Inside the list, so a selected card's ring is not clipped.
            .when(index == 0, |line| line.pt(metrics::PADDING));
        for card_index in row.cards.clone() {
            let item = &self.items[card_index];
            let width =
                layout::clamp_shape(cards::shape(item, self.previews.read(cx))) * row.height;
            let selected = self.selected == Some(card_index);
            let picture = item.pdf_id.as_deref().and_then(|id| {
                self.previews
                    .update(cx, |previews, cx| previews.picture(id, cx))
            });
            line = line.child(
                cards::card(item, picture, width, row.height, selected, cx)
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
                    .test_support(),
            );
        }
        line.into_any_element()
    }

    fn title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (background, border, foreground, muted, fill) = (
            theme.background,
            theme.border,
            theme.foreground,
            theme.muted_foreground,
            theme.muted,
        );
        let title_font = crate::theme::title_font(cx);
        // Each tab takes an equal share of the track and shows as much of
        // its title as fits. The tab in front sits on the content color.
        let tab = |id: ElementId, label: SharedString, front: bool| {
            div()
                .id(id)
                .role(Role::Tab)
                .aria_label(label.clone())
                .h_full()
                .min_w_0()
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(4.))
                .rounded(px(6.))
                .text_size(px(12.))
                .text_color(if front { foreground } else { muted })
                .when(front, |tab| {
                    tab.bg(background).border_1().border_color(border)
                })
                .when(!front, |tab| tab.hover(|tab| tab.bg(fill)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_family(title_font.clone())
                        .truncate()
                        .child(label),
                )
        };
        let reader_tabs: Vec<AnyElement> = self
            .readers
            .iter()
            .enumerate()
            .map(|(index, reader)| {
                let front = self.front == Some(index);
                tab(("tab", index).into(), reader.read(cx).title.clone(), front)
                    .flex_1()
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.bring_to_front(Some(index), cx)),
                    )
                    .when(front, |tab| {
                        tab.child(
                            Button::new(("close-tab", index))
                                .ghost()
                                .xsmall()
                                .icon(IconName::Close)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.close_tab(index, cx);
                                })),
                        )
                    })
                    .test_support()
                    .into_any_element()
            })
            .collect();
        let (title, subtitle) = match self.front_reader().map(|reader| reader.read(cx)) {
            Some(reader) => (
                "Reading".to_string(),
                match reader.page_count() {
                    0 => String::new(),
                    count => format!("{count} pages"),
                },
            ),
            None => (self.scope_title(), format!("{} papers", self.items.len())),
        };
        // gpui-component's bar moves the window and, on Windows and Linux,
        // draws the window controls. It paints a gradient; the window's blur
        // shows through Paper's.
        let bar = theme.title_bar;
        TitleBar::new()
            .h(metrics::TITLE_BAR_HEIGHT)
            .pl(metrics::TITLE_BAR_START)
            .bg(bar)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(metrics::GAP)
                    .pr(metrics::TITLE_BAR_END)
                    .child(
                        div()
                            .flex_none()
                            .w(metrics::TITLE_WIDTH)
                            .child(div().text_size(px(13.)).truncate().child(title))
                            .child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(muted)
                                    .truncate()
                                    .child(subtitle),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h(metrics::TAB_TRACK_HEIGHT)
                            .p(px(2.))
                            .gap(px(2.))
                            .flex()
                            .rounded(px(8.))
                            .bg(fill)
                            .id("tabs")
                            .role(Role::TabList)
                            // A tab click must not start a window drag. On Windows a
                            // press on the bar starts the system move loop, which
                            // swallows the release, unless the tabs occlude it.
                            .occlude()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                tab("tab-library".into(), "Library".into(), self.front.is_none())
                                    .flex_none()
                                    .w(px(72.))
                                    .on_click(
                                        cx.listener(|this, _, _, cx| this.bring_to_front(None, cx)),
                                    )
                                    .test_support(),
                            )
                            .children(reader_tabs),
                    ),
            )
    }

    fn sidebar(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, accent_bg, accent_fg, hover) = (
            theme.muted_foreground,
            theme.sidebar_accent,
            theme.sidebar_accent_foreground,
            theme.list_hover,
        );
        let group = move |label: &'static str| {
            div()
                .pt(px(12.))
                .pb(px(4.))
                .px(px(12.))
                .text_size(px(11.))
                .text_color(muted)
                .child(label)
        };
        let row = move |id: ElementId, label: SharedString, selected: bool, depth: i64| {
            div()
                .id(id)
                .role(Role::Link)
                .aria_label(label.clone())
                .h(metrics::SIDEBAR_ROW_HEIGHT)
                .mx(px(8.))
                .pl(px(8. + 16. * depth as f32))
                .pr(px(8.))
                .flex()
                .items_center()
                .rounded(px(6.))
                .text_size(px(13.))
                .when(selected, |row| row.bg(accent_bg).text_color(accent_fg))
                .when(!selected, |row| row.hover(|row| row.bg(hover)))
                // A flex item does not shrink below its text without min_w_0,
                // so the ellipsis needs this wrapper.
                .child(div().flex_1().min_w_0().truncate().child(label))
        };
        if let Some(reader) = self.front_reader() {
            // A reader tab: its table of contents, then the works it cites.
            // The section that holds the page at the top of the screen is
            // selected.
            let (outline, current) = {
                let reader = reader.read(cx);
                (reader.outline().to_vec(), reader.current_page())
            };
            let active = outline
                .iter()
                .rposition(|item| item.page.is_some_and(|page| page <= current));
            return div()
                .id("sidebar")
                .w(metrics::SIDEBAR_WIDTH)
                .flex_none()
                .h_full()
                .overflow_y_scroll()
                .child(group("Contents"))
                .when(outline.is_empty(), |list| {
                    list.child(
                        div()
                            .px(px(12.))
                            .text_size(px(12.))
                            .text_color(muted)
                            .child("This PDF has no table of contents."),
                    )
                })
                .children(outline.into_iter().enumerate().map(|(index, item)| {
                    let reader = reader.clone();
                    let page = item.page;
                    row(
                        ("outline", index).into(),
                        item.title.into(),
                        Some(index) == active,
                        item.depth as i64,
                    )
                    .on_click(move |_, _, cx| {
                        if let Some(page) = page {
                            reader.update(cx, |reader, cx| reader.go_to_page(page, cx));
                        }
                    })
                    .test_support()
                }))
                .child(group("References"))
                .child(crate::references::panel(reader, window, cx))
                .child(div().h(px(12.)))
                .into_any_element();
        }
        let scope_row = |id: ElementId, label: SharedString, scope: Scope, depth: i64| {
            let selected = self.query.scope == scope;
            row(id, label, selected, depth)
                .on_click(cx.listener(move |this, _, _, cx| this.set_scope(scope.clone(), cx)))
                .test_support()
        };
        let fixed = [
            ("All Papers", Scope::All),
            ("Unread", Scope::Unread),
            ("Recently Added", Scope::RecentlyAdded),
            ("No PDF", Scope::NoPdf),
        ];
        div()
            .id("sidebar")
            .w(metrics::SIDEBAR_WIDTH)
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .child(
                div().px(px(8.)).pt(px(8.)).child(
                    Input::new(&self.search)
                        .small()
                        .cleanable(true)
                        .prefix(Icon::new(IconName::Search).size_3().text_color(muted)),
                ),
            )
            .child(group("Library"))
            .children(fixed.into_iter().map(|(label, scope)| {
                scope_row(
                    ElementId::Name(format!("scope-{label}").into()),
                    label.into(),
                    scope,
                    0,
                )
            }))
            .child(group("Collections"))
            .children(self.collections.iter().map(|node| {
                let scope = Scope::Collection {
                    id: node.id.clone(),
                };
                scope_row(
                    ElementId::Name(format!("collection-{}", node.id).into()),
                    node.name.clone().into(),
                    scope,
                    node.depth,
                )
            }))
            .child(group("Tags"))
            .children(self.tags.iter().map(|tag| {
                let scope = Scope::Tag { id: tag.id.clone() };
                let color = tag.color.as_deref().and_then(crate::inspector::parse_hex);
                scope_row(
                    ElementId::Name(format!("tag-{}", tag.id).into()),
                    tag.name.clone().into(),
                    scope,
                    0,
                )
                .when_some(color, |row, color| {
                    row.child(
                        div()
                            .flex_none()
                            .size(metrics::TAG_DOT)
                            .rounded_full()
                            .bg(color),
                    )
                })
            }))
            .into_any_element()
    }

    /// The sidebar's name for the papers the library shows now.
    fn scope_title(&self) -> String {
        let name = match &self.query.scope {
            Scope::All => "All Papers".to_string(),
            Scope::Unread => "Unread".to_string(),
            Scope::RecentlyAdded => "Recently Added".to_string(),
            Scope::NoPdf => "No PDF".to_string(),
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
        };
        if self.query.text.trim().is_empty() {
            name
        } else {
            format!("Search in {name}")
        }
    }

    /// Adds dropped PDFs to the library. The engine copies each file into
    /// the library and leaves the original where it was; its observer then
    /// tells the window about the new paper.
    fn import(&mut self, paths: &ExternalPaths, cx: &mut Context<Self>) {
        for path in paths.paths() {
            if !path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("pdf"))
            {
                continue;
            }
            let engine = self.engine.clone();
            let path = path.display().to_string();
            cx.background_executor()
                .spawn(async move {
                    if let Err(error) = engine.import_pdf(&path).await {
                        eprintln!("paper-app: cannot add {path}: {error}");
                    }
                })
                .detach();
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
        self.rows.clear();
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
        let Some(item) = self.inspected(cx) else {
            return div().into_any_element();
        };
        let (id, favorite) = (item.id.clone(), item.favorite);
        if self.detail.as_ref().is_none_or(|detail| detail.id != id) {
            self.abstract_expanded = false;
            self.detail = self.engine.item_detail(&id).ok();
        }
        let Some(detail) = self.detail.clone() else {
            return div().into_any_element();
        };
        let collections = self.collections.clone();
        crate::inspector::inspector(&detail, favorite, self.abstract_expanded, &collections, cx)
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

    pub fn copy_bibtex(&mut self, id: &str, cx: &mut Context<Self>) {
        match self.engine.bibtex(&[id.to_string()]) {
            Ok(bibtex) => cx.write_to_clipboard(ClipboardItem::new_string(bibtex)),
            Err(error) => eprintln!("paper-app: cannot make the BibTeX: {error}"),
        }
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        let center =
            metrics::center_width(window.viewport_size().width) - 2. * f32::from(metrics::PADDING);
        self.layout_rows(center.max(100.), cx);
        if std::mem::take(&mut self.reveal_selected)
            && let Some(selected) = self.selected
            && let Some(row) = self
                .rows
                .iter()
                .position(|row| row.cards.contains(&selected))
        {
            self.list_state.scroll_to_reveal_item(row);
        }
        let palette = self.palette.as_ref().map(|(palette, _, _)| palette.clone());
        let theme = cx.theme();
        let foreground = theme.foreground;
        let content = theme.background;
        let border = theme.border;
        let drop_target = theme.primary.opacity(0.08);
        let center = match self.front_reader() {
            Some(reader) => div().size_full().child(reader.clone()),
            None if self.items.is_empty() => div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(theme.muted_foreground)
                .child(self.empty_message()),
            None => div().size_full().child(
                list(
                    self.list_state.clone(),
                    cx.processor(|this, index, _, cx| this.render_row(index, cx)),
                )
                .size_full(),
            ),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .text_color(foreground)
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::zoom_in))
            .on_action(cx.listener(Self::zoom_out))
            .on_action(cx.listener(Self::fit_width))
            .on_action(cx.listener(Self::close_front_tab))
            .on_action(cx.listener(Self::open_selected))
            .on_action(cx.listener(Self::next_tab))
            .on_action(cx.listener(Self::find))
            .on_action(cx.listener(Self::previous_tab))
            .on_action(cx.listener(Self::toggle_command_palette))
            .on_action(cx.listener(Self::show_commands))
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
            .on_action(cx.listener(|this, _: &GoToPage, window, cx| {
                if let Some(reader) = this.front_reader() {
                    reader.update(cx, |reader, cx| reader.focus_page_field(window, cx));
                }
            }))
            .child(self.title_bar(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(self.sidebar(window, cx))
                    .child(
                        div()
                            .id("center")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .bg(content)
                            .drag_over::<ExternalPaths>(move |style, _, _, _| style.bg(drop_target))
                            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                                this.import(paths, cx)
                            }))
                            .border_l_1()
                            .border_r_1()
                            .border_color(border)
                            .child(center),
                    )
                    .child(
                        div()
                            .w(metrics::INSPECTOR_WIDTH)
                            .flex_none()
                            .h_full()
                            .child(self.inspector(cx)),
                    ),
            )
            .when_some(palette, |root, palette| root.child(palette))
    }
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
