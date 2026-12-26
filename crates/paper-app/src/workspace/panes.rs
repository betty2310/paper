//! A reader tab's panes: one PDF, or two side by side. The panes can show two
//! PDFs or two places in one, and each has its own page, zoom, history, and
//! search.
//!
//! One pane of a split is in use. The keys, the menus, the sidebar, and
//! Present act on it, and its controls show at full strength. A click in the
//! other pane, or on its title in the tab, puts that one in use.
//!
//! A PDF has one tab. Opened beside another, it moves out of its own tab, and
//! a PDF that loses its place in a split goes back to a tab of its own.

use std::time::Instant;

use super::*;
use crate::item_menu::run;
use crate::reader::{Pane, ReaderEvent};
use crate::{ChooseBeside, OpenBeside, SeparatePanes, SplitRight, SwapPanes, SwitchPane};

/// Where a PDF opens.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OpenIn {
    Tab,
    /// Beside the PDF the user reads, or read last.
    Beside,
}

pub(super) struct ReaderTab {
    /// One reader, or the left and the right one.
    panes: Vec<Entity<Reader>>,
    /// The pane in use.
    active: usize,
    /// The left pane's share of a split's width.
    share: f32,
    /// When the tab was last in front, or was made.
    shown: Instant,
}

impl ReaderTab {
    pub(super) fn new(reader: Entity<Reader>) -> Self {
        Self {
            panes: vec![reader],
            active: 0,
            share: 0.5,
            shown: Instant::now(),
        }
    }

    pub(super) fn active(&self) -> &Entity<Reader> {
        &self.panes[self.active]
    }

    pub(super) fn panes(&self) -> &[Entity<Reader>] {
        &self.panes
    }

    pub(super) fn panes_mut(&mut self) -> &mut [Entity<Reader>] {
        &mut self.panes
    }

    pub(super) fn is_split(&self) -> bool {
        self.panes.len() > 1
    }

    pub(super) fn leaves_front(&mut self) {
        self.shown = Instant::now();
    }

    pub(super) fn pane_of(&self, item_id: &str, cx: &App) -> Option<usize> {
        self.panes
            .iter()
            .position(|reader| reader.read(cx).item_id == item_id)
    }

    /// The pane a PDF opened beside this tab's goes in.
    fn side(&self) -> usize {
        if self.is_split() { 1 - self.active } else { 1 }
    }

    /// The titles in the tab, in pane order: one when both panes show the
    /// same PDF.
    pub(super) fn titles(&self, cx: &App) -> Vec<SharedString> {
        let mut titles: Vec<SharedString> = Vec::new();
        let first = &self.panes[0].read(cx).item_id;
        for (pane, reader) in self.panes.iter().enumerate() {
            let reader = reader.read(cx);
            if pane == 0 || &reader.item_id != first {
                titles.push(reader.title.clone());
            }
        }
        titles
    }

    /// Takes a reader out. The one that stays has the tab to itself.
    fn take(&mut self, pane: usize) -> Entity<Reader> {
        let reader = self.panes.remove(pane);
        self.active = 0;
        self.share = 0.5;
        reader
    }

    fn swap(&mut self) {
        self.panes.swap(0, 1);
        self.active = 1 - self.active;
        self.share = 1. - self.share;
    }
}

/// The widths of the left and the right pane in `width`, less the line
/// between them. Neither gets less than `PANE_MIN_WIDTH`, unless there is no
/// room for two such panes; then they are equal.
fn pane_widths(width: f32, share: f32) -> [f32; 2] {
    let room = width - 1.;
    let least = f32::from(metrics::PANE_MIN_WIDTH).min((room / 2.).floor());
    let left = (room * share).round().clamp(least, room - least);
    [left, room - left]
}

/// The line between two panes while a drag moves it. The drag shows nothing
/// under the pointer.
#[derive(Clone, Copy)]
struct PaneDivider;

impl Render for PaneDivider {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// A title in quotes for a menu item, cut so the menu stays narrow.
fn quoted(title: &str) -> String {
    const LONGEST: usize = 36;
    if title.chars().count() <= LONGEST {
        return format!("\u{201c}{title}\u{201d}");
    }
    let cut: String = title.chars().take(LONGEST - 1).collect();
    format!("\u{201c}{}\u{2026}\u{201d}", cut.trim_end())
}

impl Workspace {
    /// Every open reader, in tab order.
    pub(super) fn readers(&self) -> impl Iterator<Item = &Entity<Reader>> {
        self.tabs.iter().flat_map(ReaderTab::panes)
    }

    /// The tab and pane that show the paper.
    pub(super) fn position_of(&self, item_id: &str, cx: &App) -> Option<(usize, usize)> {
        self.tabs
            .iter()
            .enumerate()
            .find_map(|(tab, panes)| Some((tab, panes.pane_of(item_id, cx)?)))
    }

    /// The tab a PDF opens beside: the one in front, or behind the library
    /// the one that was in front last.
    pub(super) fn beside_tab(&self) -> Option<usize> {
        self.front
            .or_else(|| (0..self.tabs.len()).max_by_key(|tab| self.tabs[*tab].shown))
    }

    /// The menu item that opens the paper beside the PDF read last, or
    /// `None` when there is no such PDF, or it is the paper itself.
    pub fn open_beside_label(&self, item_id: &str, cx: &App) -> Option<String> {
        let reader = self.tabs[self.beside_tab()?].active().read(cx);
        (reader.item_id != item_id).then(|| format!("Open Beside {}", quoted(&reader.title)))
    }

    /// Redraws with the reader, and does what it asks for.
    pub(super) fn follow_reader(&self, reader: &Entity<Reader>, cx: &mut Context<Self>) {
        // The sidebar shows the outline, which arrives after the PDF opens.
        cx.observe(reader, |_, _, cx| cx.notify()).detach();
        cx.subscribe(reader, Self::on_reader_event).detach();
    }

    /// The tab and the pane that show `reader`.
    fn pane_of(&self, reader: &Entity<Reader>) -> Option<(usize, usize)> {
        self.tabs.iter().enumerate().find_map(|(tab, panes)| {
            let pane = panes.panes.iter().position(|other| other == reader)?;
            Some((tab, pane))
        })
    }

    fn on_reader_event(
        &mut self,
        reader: Entity<Reader>,
        event: &ReaderEvent,
        cx: &mut Context<Self>,
    ) {
        match event {
            ReaderEvent::AnnotationsChanged => {
                // The inspector lists the paper's highlights and notes.
                self.detail = None;
                let changed = reader.read(cx);
                let (attachment, annotations) = (
                    changed.attachment_id.clone(),
                    changed.annotations().to_vec(),
                );
                let others: Vec<Entity<Reader>> = self
                    .readers()
                    .filter(|other| **other != reader && other.read(cx).attachment_id == attachment)
                    .cloned()
                    .collect();
                for other in others {
                    other.update(cx, |other, cx| {
                        other.set_annotations(annotations.clone(), cx)
                    });
                }
            }
            ReaderEvent::Used => {
                if let Some((tab, pane)) = self.pane_of(&reader) {
                    self.activate_pane(tab, pane, cx);
                }
            }
            ReaderEvent::ShowBeside { page, top } => {
                let Some((tab, pane)) = self.pane_of(&reader) else {
                    return;
                };
                let attachment = &reader.read(cx).attachment_id;
                let beside = self.tabs[tab]
                    .panes
                    .iter()
                    .find(|other| **other != reader && other.read(cx).attachment_id == *attachment)
                    .cloned();
                let beside = match beside {
                    Some(beside) => beside,
                    None => {
                        let Some(second) = self.duplicate(&reader, cx) else {
                            return;
                        };
                        let side = if self.tabs[tab].is_split() {
                            1 - pane
                        } else {
                            1
                        };
                        self.put(tab, side, second.clone(), cx);
                        second
                    }
                };
                // The pane with the link stays in use: the user reads on
                // there, with the figure or the equation beside it.
                beside.update(cx, |beside, cx| beside.show_destination(*page, *top, cx));
            }
        }
    }

    /// A second reader of the same PDF at the same place.
    fn duplicate(&self, reader: &Entity<Reader>, cx: &mut Context<Self>) -> Option<Entity<Reader>> {
        let shown = reader.read(cx).shown()?;
        let second = reader.update(cx, |reader, cx| cx.new(|cx| reader.duplicate(shown, cx)));
        self.follow_reader(&second, cx);
        Some(second)
    }

    /// Adds a new reader where `place` says, and shows it.
    pub(super) fn place_reader(
        &mut self,
        reader: Entity<Reader>,
        place: OpenIn,
        cx: &mut Context<Self>,
    ) {
        self.follow_reader(&reader, cx);
        match self.beside_tab() {
            Some(tab) if place == OpenIn::Beside => {
                let side = self.tabs[tab].side();
                self.save_reading_position(cx);
                self.put(tab, side, reader, cx);
                self.activate_pane(tab, side, cx);
            }
            _ => {
                self.tabs.push(ReaderTab::new(reader));
                self.bring_to_front(Some(self.tabs.len() - 1), cx);
            }
        }
    }

    /// Shows a paper that is open already where `place` says. False when it
    /// is not open.
    pub(super) fn show_open(
        &mut self,
        item_id: &str,
        place: OpenIn,
        cx: &mut Context<Self>,
    ) -> bool {
        if place == OpenIn::Beside
            && let Some(tab) = self.beside_tab()
        {
            let beside = &self.tabs[tab];
            // A split that shows it already stays as it is.
            if !beside.is_split() || beside.pane_of(item_id, cx).is_none() {
                return self.show_in_pane(item_id, tab, beside.side(), cx);
            }
        }
        match self.position_of(item_id, cx) {
            Some((tab, pane)) => {
                self.activate_pane(tab, pane, cx);
                true
            }
            None => false,
        }
    }

    /// Shows an open paper on the given side of `tab`, which splits it. In
    /// a split it takes that pane's place, or changes sides. False when the
    /// paper is not open.
    fn show_in_pane(
        &mut self,
        item_id: &str,
        mut tab: usize,
        side: usize,
        cx: &mut Context<Self>,
    ) -> bool {
        self.save_reading_position(cx);
        match self.tabs[tab].pane_of(item_id, cx) {
            Some(pane) if self.tabs[tab].is_split() => {
                if pane != side {
                    self.tabs[tab].swap();
                }
            }
            // Its own tab: the same PDF twice.
            Some(_) => {
                let reader = self.tabs[tab].active().clone();
                let Some(second) = self.duplicate(&reader, cx) else {
                    return true;
                };
                self.put(tab, side, second, cx);
            }
            None => {
                let Some((from, pane)) = self.position_of(item_id, cx) else {
                    return false;
                };
                let reader = self.tabs[from].take(pane);
                if self.tabs[from].panes.is_empty() {
                    self.tabs.remove(from);
                    self.front = self.front.map(|front| front - usize::from(front > from));
                    tab -= usize::from(tab > from);
                }
                self.put(tab, side, reader, cx);
            }
        }
        self.activate_pane(tab, side, cx);
        true
    }

    /// Puts a reader on one side of the tab. In a split it takes the place
    /// of the PDF there. The pane in use stays the same.
    fn put(&mut self, tab: usize, side: usize, reader: Entity<Reader>, cx: &mut Context<Self>) {
        let split = &mut self.tabs[tab];
        if split.is_split() {
            let old = std::mem::replace(&mut split.panes[side], reader);
            self.own_tab(old, tab + 1, cx);
        } else {
            split.panes.insert(side, reader);
            split.active = 1 - side;
        }
        self.publish_tabs(cx);
        cx.notify();
    }

    /// Gives a reader that left a split its own tab at `at`, or closes it
    /// when the PDF still shows elsewhere.
    fn own_tab(&mut self, reader: Entity<Reader>, at: usize, cx: &mut Context<Self>) {
        let item_id = reader.read(cx).item_id.clone();
        if self.position_of(&item_id, cx).is_some() {
            return;
        }
        self.tabs.insert(at, ReaderTab::new(reader));
        self.front = self.front.map(|front| front + usize::from(front >= at));
    }

    /// Brings the tab to the front with the given pane in use and the
    /// keyboard in it.
    pub(super) fn activate_pane(&mut self, tab: usize, pane: usize, cx: &mut Context<Self>) {
        if self.tabs[tab].active != pane {
            self.save_reading_position(cx);
            self.save_notes(cx);
            self.tabs[tab].active = pane;
            self.publish_tabs(cx);
            cx.notify();
        }
        self.focus_pane |= self.tabs[tab].is_split();
        self.bring_to_front(Some(tab), cx);
    }

    /// Closes one pane of a split. The other PDF gets the whole tab.
    fn close_pane(&mut self, tab: usize, pane: usize, cx: &mut Context<Self>) {
        self.save_reading_position(cx);
        let closed = self.tabs[tab].take(pane);
        let item_id = closed.read(cx).item_id.clone();
        self.forget_reader(&item_id, cx);
        self.focus_pane = true;
        self.publish_tabs(cx);
        cx.notify();
    }

    /// Closes every pane that shows the paper, and the tabs that leaves
    /// empty.
    pub(super) fn close_item(&mut self, item_id: &str, cx: &mut Context<Self>) {
        while let Some((tab, pane)) = self.position_of(item_id, cx) {
            if self.tabs[tab].is_split() {
                self.close_pane(tab, pane, cx);
            } else {
                self.close_tab(tab, cx);
            }
        }
    }

    /// ⌘W: the pane in use of a split, else the tab.
    pub(super) fn close_front(&mut self, tab: usize, cx: &mut Context<Self>) {
        if self.tabs[tab].is_split() {
            self.close_pane(tab, self.tabs[tab].active, cx);
        } else {
            self.close_tab(tab, cx);
        }
    }

    /// Shows the PDF of `tab` twice, with the new pane on the right in use.
    fn split_tab(&mut self, tab: usize, cx: &mut Context<Self>) {
        if !self.tabs[tab].is_split() {
            let item_id = self.tabs[tab].active().read(cx).item_id.clone();
            self.show_in_pane(&item_id, tab, 1, cx);
        }
    }

    pub(super) fn split_right(&mut self, _: &SplitRight, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.front {
            self.split_tab(tab, cx);
        }
    }

    pub(super) fn switch_pane(&mut self, _: &SwitchPane, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.front_split() {
            self.activate_pane(tab, 1 - self.tabs[tab].active, cx);
        }
    }

    pub(super) fn swap_panes(&mut self, _: &SwapPanes, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.front_split() {
            self.tabs[tab].swap();
            self.publish_tabs(cx);
            cx.notify();
        }
    }

    pub(super) fn separate_panes(
        &mut self,
        _: &SeparatePanes,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = self.front_split() {
            self.separate(tab, cx);
        }
    }

    /// Gives the PDF not in use a tab of its own again.
    fn separate(&mut self, tab: usize, cx: &mut Context<Self>) {
        self.save_reading_position(cx);
        let pane = 1 - self.tabs[tab].active;
        let reader = self.tabs[tab].take(pane);
        self.own_tab(reader, tab + 1, cx);
        self.publish_tabs(cx);
        cx.notify();
    }

    /// The tab in front when it is a split.
    fn front_split(&self) -> Option<usize> {
        self.front.filter(|tab| self.tabs[*tab].is_split())
    }

    /// Opens the library's selected paper beside the PDF read last.
    pub(super) fn open_selected_beside(
        &mut self,
        _: &OpenBeside,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let (None, Some(selected)) = (self.front, self.selected)
            && let Some(item) = self.items.get(selected).cloned()
        {
            self.open_item(&item, OpenIn::Beside, cx);
        }
    }

    /// Opens a paper the library lists beside the PDF read last.
    pub fn open_beside(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(item) = self.items.iter().find(|item| item.id == id).cloned() {
            self.open_item(&item, OpenIn::Beside, cx);
        }
    }

    /// The least width of the content: room for the panes of a split.
    pub(super) fn content_min_width(&self) -> Pixels {
        match self.front_split() {
            Some(_) => metrics::PANE_MIN_WIDTH * 2. + px(1.),
            None => metrics::CONTENT_MIN_WIDTH,
        }
    }

    /// Keeps the keyboard and the pane in use together: a pane put in use
    /// takes the keyboard, and one that has the keyboard is in use.
    ///
    /// Keys reach the window's shortcuts only through the element in focus,
    /// so a closed pane or a tab that left the front gives the keyboard to
    /// the PDF in front, or to the window.
    pub(super) fn sync_pane_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = std::mem::take(&mut self.focus_pane);
        let focused = window.focused(cx);
        let holder = focused.as_ref().and_then(|focused| {
            self.readers().find(|reader| {
                let focus = reader.read(cx).focus_handle();
                focus == focused || focus.contains(focused, window)
            })
        });
        let shown = self.front.map(|front| &self.tabs[front]);
        let pane = holder.and_then(|holder| {
            let panes = &shown?.panes;
            panes.iter().position(|reader| reader == holder)
        });
        // A dialog that closes has no focus for a moment, then gives it back.
        let lost = match focused {
            Some(_) => holder.is_some() && pane.is_none(),
            None => !window.has_active_dialog(cx),
        };
        match (shown, pane) {
            (Some(tab), Some(pane)) if pane == tab.active => {}
            (Some(tab), _) if wanted || lost => {
                let focus = tab.active().read(cx).focus_handle().clone();
                window.focus(&focus, cx);
            }
            (Some(_), Some(pane)) => {
                if let Some(front) = self.front {
                    self.tabs[front].active = pane;
                    self.publish_tabs(cx);
                }
            }
            (None, _) if lost => window.focus(&self.focus, cx),
            _ => {}
        }
    }

    /// The panes of the tab in front, with the line between them.
    pub(super) fn render_panes(
        &self,
        tab: usize,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let border = cx.theme().border;
        let split = self.tabs[tab].is_split();
        let active = self.tabs[tab].active;
        let widths = pane_widths(width, self.tabs[tab].share);
        for (pane, reader) in self.tabs[tab].panes.iter().enumerate() {
            let width = if split { widths[pane] } else { width };
            let active = pane == active;
            reader.update(cx, |reader, _| {
                reader.set_pane(Pane {
                    width,
                    split,
                    active,
                })
            });
        }
        let panes = &self.tabs[tab].panes;
        if !split {
            return div()
                .relative()
                .size_full()
                .child(panes[0].clone())
                .children(self.drop_zones(tab, None, cx))
                .into_any_element();
        }
        let pane = |pane: usize| {
            div()
                .id(("pane", pane))
                .flex_none()
                .w(px(widths[pane]))
                .h_full()
                .when(pane != active, |area| {
                    // Before the click reaches what is under it, which may
                    // then take the keyboard itself.
                    area.capture_any_mouse_down(
                        cx.listener(move |this, _, _, cx| this.activate_pane(tab, pane, cx)),
                    )
                })
                .child(panes[pane].clone())
        };
        div()
            .relative()
            .size_full()
            .flex()
            .child(pane(0))
            .child(div().flex_none().w(px(1.)).h_full().bg(border))
            .child(pane(1))
            .child(self.pane_divider(tab, widths[0], width, cx))
            .children(self.drop_zones(tab, Some(widths[0]), cx))
            .into_any_element()
    }

    /// The area over the line between two panes. A drag moves the line, and
    /// a double click puts it back in the middle.
    fn pane_divider(
        &self,
        tab: usize,
        left: f32,
        width: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let start = self.panel_room(PanelEdge::Sidebar);
        div()
            .id("pane-divider")
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(left) + EDGE_CENTER - metrics::PANEL_EDGE_HIT_WIDTH / 2.)
            .w(metrics::PANEL_EDGE_HIT_WIDTH)
            .occlude()
            .cursor_col_resize()
            .on_drag(PaneDivider, |divider, _, _, cx| cx.new(|_| *divider))
            .on_drag_move(
                cx.listener(move |this, event: &DragMoveEvent<PaneDivider>, _, cx| {
                    let x = f32::from(event.event.position.x - start - EDGE_CENTER);
                    // Kept in range, so the line follows the pointer back.
                    let [left, right] = pane_widths(width, x / (width - 1.));
                    this.tabs[tab].share = left / (left + right);
                    cx.notify();
                }),
            )
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                if event.click_count() == 2 {
                    this.tabs[tab].share = 0.5;
                    cx.notify();
                }
            }))
            .test_support()
    }

    /// While a drag runs, the places a dragged tab goes: each half of the
    /// tab, or each pane of a split. `left` is the left pane's width.
    fn drop_zones(&self, tab: usize, left: Option<f32>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if !cx.has_active_drag() {
            return Vec::new();
        }
        let theme = cx.theme();
        let (fill, line) = (theme.primary.opacity(0.12), theme.primary.opacity(0.5));
        [0, 1]
            .into_iter()
            .map(|side| {
                let left = left.map_or(relative(0.5).into(), |left| Length::from(px(left)));
                div()
                    .id(("drop-zone", side))
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .map(|zone| match side {
                        0 => zone.left_0().w(left),
                        _ => zone.left(left).right_0(),
                    })
                    .drag_over::<DraggedPaper>(move |zone, _, _, _| {
                        zone.bg(fill).border_1().border_color(line)
                    })
                    .on_drop(cx.listener(move |this, paper: &DraggedPaper, _, cx| {
                        this.show_in_pane(&paper.id, tab, side, cx);
                    }))
                    .into_any_element()
            })
            .collect()
    }

    /// The titles of a tab. In a split of two PDFs, the title of the pane in
    /// use stands out, and a click on a title puts its pane in use.
    pub(super) fn tab_titles(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let tab = &self.tabs[index];
        let titles = tab.titles(cx);
        let [first, second] = titles.as_slice() else {
            return tab_title(titles[0].clone()).into_any_element();
        };
        let title = |pane: usize, title: &SharedString| {
            div()
                .id(("tab-pane", index * 2 + pane))
                .flex_initial()
                .min_w_0()
                .truncate()
                .when(self.front == Some(index) && tab.active != pane, |title| {
                    title.text_color(muted)
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.activate_pane(index, pane, cx)
                }))
                .child(title.clone())
        };
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .gap(metrics::GAP)
            .child(title(0, first))
            .child(
                div()
                    .flex_none()
                    .w(px(1.))
                    .h(metrics::SEPARATOR_HEIGHT)
                    .bg(border),
            )
            .child(title(1, second))
            .into_any_element()
    }

    /// The tab bar's split button, and the menu it opens: what to show
    /// beside the PDF, and what to do with a split.
    pub(super) fn split_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let workspace = cx.entity().downgrade();
        Self::toolbar_button("split", Lucide::Columns2, "Split").dropdown_menu_with_anchor(
            Anchor::TopRight,
            move |menu: PopupMenu, _, cx| match workspace.upgrade() {
                Some(this) => this.read(cx).split_menu(menu, &workspace, cx),
                None => menu,
            },
        )
    }

    fn split_menu(&self, mut menu: PopupMenu, workspace: &WeakEntity<Self>, cx: &App) -> PopupMenu {
        let Some(front) = self.front else {
            return menu;
        };
        let tab = &self.tabs[front];
        if tab.is_split() {
            menu = menu
                .item(
                    PopupMenuItem::new("Switch Pane")
                        .action(Box::new(SwitchPane))
                        .on_click(run(workspace, |this, window, cx| {
                            this.switch_pane(&SwitchPane, window, cx)
                        })),
                )
                .item(
                    PopupMenuItem::new("Swap Panes")
                        .on_click(run(workspace, |this, window, cx| {
                            this.swap_panes(&SwapPanes, window, cx)
                        })),
                );
            if tab.titles(cx).len() > 1 {
                menu = menu.item(
                    PopupMenuItem::new("Separate into Tabs")
                        .on_click(run(workspace, |this, window, cx| {
                            this.separate_panes(&SeparatePanes, window, cx)
                        })),
                );
            }
            menu = menu.item(
                PopupMenuItem::new("Close Pane")
                    .action(Box::new(CloseTab))
                    .on_click(run(workspace, |this, window, cx| {
                        this.close_front_tab(&CloseTab, window, cx)
                    })),
            );
        } else {
            menu = menu.item(
                PopupMenuItem::new("Split Right")
                    .action(Box::new(SplitRight))
                    .on_click(run(workspace, |this, window, cx| {
                        this.split_right(&SplitRight, window, cx)
                    })),
            );
        }
        menu = menu.separator().label("Open Beside");
        for (index, other) in self.tabs.iter().enumerate() {
            if index == front {
                continue;
            }
            for reader in other.panes() {
                let reader = reader.read(cx);
                let id = reader.item_id.clone();
                if tab.pane_of(&id, cx).is_none() {
                    menu = menu.item(PopupMenuItem::new(reader.title.clone()).on_click(run(
                        workspace,
                        move |this, _, cx| {
                            this.show_open(&id, OpenIn::Beside, cx);
                        },
                    )));
                }
            }
        }
        menu.max_w(metrics::SPLIT_MENU_MAX_WIDTH).item(
            PopupMenuItem::new("Choose a Paper\u{2026}")
                .on_click(run(workspace, |this, window, cx| {
                    this.choose_beside(&ChooseBeside, window, cx)
                })),
        )
    }

    /// The menu a right click opens on a reader tab.
    pub(super) fn tab_menu(
        &self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
        let workspace = cx.entity().downgrade();
        let id = self.tabs[index].active().read(cx).item_id.clone();
        move |mut menu, _, cx| {
            let Some(this) = workspace.upgrade() else {
                return menu;
            };
            let this = this.read(cx);
            let Some((tab, _)) = this.position_of(&id, cx) else {
                return menu;
            };
            if !this.tabs[tab].is_split() {
                let item = PopupMenuItem::new("Split Right").on_click(run(&workspace, {
                    let id = id.clone();
                    move |this, _, cx| {
                        if let Some((tab, _)) = this.position_of(&id, cx) {
                            this.split_tab(tab, cx)
                        }
                    }
                }));
                menu = menu.item(item);
                if this.front != Some(tab)
                    && let Some(label) = this.open_beside_label(&id, cx)
                {
                    let id = id.clone();
                    menu = menu.item(PopupMenuItem::new(label).on_click(run(
                        &workspace,
                        move |this, _, cx| {
                            this.show_open(&id, OpenIn::Beside, cx);
                        },
                    )));
                }
            } else if this.tabs[tab].titles(cx).len() > 1 {
                let id = id.clone();
                menu = menu.item(PopupMenuItem::new("Separate into Tabs").on_click(run(
                    &workspace,
                    move |this, _, cx| {
                        if let Some((tab, _)) = this.position_of(&id, cx) {
                            this.separate(tab, cx)
                        }
                    },
                )));
            }
            let id = id.clone();
            menu.separator()
                .item(PopupMenuItem::new("Close Tab").on_click(run(
                    &workspace,
                    move |this, _, cx| {
                        if let Some((tab, _)) = this.position_of(&id, cx) {
                            this.close_tab(tab, cx)
                        }
                    },
                )))
        }
    }
}

/// A tab's title, cut with an ellipsis.
pub(super) fn tab_title(title: SharedString) -> Div {
    div().flex_1().min_w_0().truncate().child(title)
}

#[cfg(test)]
mod tests {
    use super::pane_widths;

    #[test]
    fn panes_keep_their_least_width_until_two_do_not_fit() {
        // The line between them takes one pixel.
        assert_eq!(pane_widths(1001., 0.5), [500., 500.]);
        assert_eq!(pane_widths(1001., 0.3), [300., 700.]);
        assert_eq!(pane_widths(1001., 0.1), [240., 760.]);
        assert_eq!(pane_widths(1001., 2.), [760., 240.]);
        assert_eq!(pane_widths(402., 0.1), [200., 201.]);
    }
}
