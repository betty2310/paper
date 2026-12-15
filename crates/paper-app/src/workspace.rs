//! The library window: title bar with tabs, sidebar, the paper cards in
//! justified rows, and the inspector.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use paper_engine::{CollectionNode, Engine, ItemQuery, ItemRow, Tag};

use crate::cards::{self, layout};
use crate::events::{ChannelObserver, EngineEvent};
use crate::theme::metrics;

pub struct Workspace {
    engine: Arc<Engine>,
    items: Vec<ItemRow>,
    collections: Vec<CollectionNode>,
    tags: Vec<Tag>,
    rows: Vec<layout::Row>,
    /// The center width the rows were made for.
    rows_width: f32,
    list_state: ListState,
    selected: Option<usize>,
    _events: Task<()>,
}

impl Workspace {
    pub fn new(
        engine: Arc<Engine>,
        capture: Option<PathBuf>,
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
        if let Some(path) = capture {
            capture_after_first_frames(path, window, cx);
        }
        let mut workspace = Self {
            engine,
            items: Vec::new(),
            collections: Vec::new(),
            tags: Vec::new(),
            rows: Vec::new(),
            rows_width: 0.,
            list_state: ListState::new(0, ListAlignment::Top, px(400.)),
            selected: Some(0),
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
        if events.contains(&EngineEvent::Items) {
            self.items = self
                .engine
                .list_items(&ItemQuery::default())
                .unwrap_or_default();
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
    fn layout_rows(&mut self, width: f32) {
        if (width - self.rows_width).abs() < 0.5 {
            return;
        }
        let shapes: Vec<f32> = self.items.iter().map(cards::shape).collect();
        self.rows = layout::justify(
            &shapes,
            width,
            metrics::CARD_TARGET_HEIGHT,
            metrics::CARD_GAP,
        );
        self.rows_width = width;
        self.list_state.reset(self.rows.len());
    }

    fn render_row(&mut self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let Some(row) = self.rows.get(index).cloned() else {
            return div().into_any_element();
        };
        let mut line = div()
            .flex()
            .gap(px(metrics::CARD_GAP))
            .px(metrics::PADDING)
            .pb(metrics::ROW_GAP);
        for card_index in row.cards.clone() {
            let item = &self.items[card_index];
            let width = layout::clamp_shape(cards::shape(item)) * row.height;
            let selected = self.selected == Some(card_index);
            line = line.child(
                cards::card(item, width, row.height, selected, cx)
                    .id(card_index)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected = Some(card_index);
                        cx.notify();
                    })),
            );
        }
        line.into_any_element()
    }

    fn title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let tab = |label: SharedString, active: bool| {
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .px(px(10.))
                .flex()
                .items_center()
                .rounded(px(6.))
                .text_size(px(12.))
                .font_family(metrics::TITLE_FONT)
                .truncate()
                .when(active, |tab| {
                    tab.bg(theme.background)
                        .border_1()
                        .border_color(theme.border)
                })
                .text_color(if active {
                    theme.foreground
                } else {
                    theme.muted_foreground
                })
                .child(label)
        };
        let open_titles: Vec<SharedString> = self
            .items
            .iter()
            .filter(|item| item.has_pdf)
            .take(2)
            .map(|item| item.title.clone().into())
            .collect();
        div()
            .id("title-bar")
            .h(metrics::TITLE_BAR_HEIGHT)
            .flex_none()
            .flex()
            .items_center()
            .gap(metrics::GAP)
            .pl(px(84.))
            .pr(metrics::PADDING)
            .border_b_1()
            .border_color(theme.title_bar_border)
            .on_mouse_down(MouseButton::Left, |event, window, _| {
                if event.click_count == 2 {
                    window.titlebar_double_click();
                } else {
                    window.start_window_move();
                }
            })
            .child(
                div()
                    .flex_none()
                    .w(px(120.))
                    .child(div().text_size(px(13.)).child("All Papers"))
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(theme.muted_foreground)
                            .child(format!("{} papers", self.items.len())),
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
                    .bg(theme.muted)
                    .child(tab("Library".into(), true).flex_none().w(px(72.)))
                    .children(open_titles.into_iter().map(|title| tab(title, false))),
            )
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let group = |label: &'static str| {
            div()
                .pt(px(12.))
                .pb(px(4.))
                .px(px(12.))
                .text_size(px(11.))
                .text_color(theme.muted_foreground)
                .child(label)
        };
        let row = |label: SharedString, selected: bool, depth: i64| {
            div()
                .h(metrics::SIDEBAR_ROW_HEIGHT)
                .mx(px(8.))
                .pl(px(8. + 16. * depth as f32))
                .pr(px(8.))
                .flex()
                .items_center()
                .rounded(px(6.))
                .text_size(px(13.))
                .truncate()
                .when(selected, |row| {
                    row.bg(theme.sidebar_accent)
                        .text_color(theme.sidebar_accent_foreground)
                })
                .child(label)
        };
        div()
            .id("sidebar")
            .w(metrics::SIDEBAR_WIDTH)
            .flex_none()
            .h_full()
            .overflow_y_scroll()
            .child(group("Library"))
            .child(row("All Papers".into(), true, 0))
            .child(row("Unread".into(), false, 0))
            .child(row("Recently Added".into(), false, 0))
            .child(row("No PDF".into(), false, 0))
            .child(group("Collections"))
            .children(
                self.collections
                    .iter()
                    .map(|node| row(node.name.clone().into(), false, node.depth)),
            )
            .child(group("Tags"))
            .children(
                self.tags
                    .iter()
                    .map(|tag| row(tag.name.clone().into(), false, 0)),
            )
    }

    fn inspector(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let item = self.selected.and_then(|index| self.items.get(index));
        div()
            .w(metrics::INSPECTOR_WIDTH)
            .flex_none()
            .h_full()
            .p(metrics::PADDING)
            .flex()
            .flex_col()
            .gap(metrics::GAP)
            .when_some(item, |panel, item| {
                panel
                    .child(
                        div()
                            .font_family(metrics::TITLE_FONT)
                            .text_size(px(20.))
                            .line_height(px(26.))
                            .child(item.title.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(13.))
                            .text_color(theme.muted_foreground)
                            .child(item.authors.clone()),
                    )
            })
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // The panes have fixed widths in the spike, so the center's width
        // follows from the window's.
        let center = f32::from(window.viewport_size().width)
            - f32::from(metrics::SIDEBAR_WIDTH + metrics::INSPECTOR_WIDTH)
            - 2. * f32::from(metrics::PADDING);
        self.layout_rows(center.max(100.));
        let theme = cx.theme();
        let foreground = theme.foreground;
        let content = theme.background;
        let border = theme.border;
        div()
            .size_full()
            .flex()
            .flex_col()
            .text_color(foreground)
            .child(self.title_bar(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(self.sidebar(cx))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .pt(metrics::PADDING)
                            .bg(content)
                            .border_l_1()
                            .border_r_1()
                            .border_color(border)
                            .child(
                                list(
                                    self.list_state.clone(),
                                    cx.processor(|this, index, _, cx| this.render_row(index, cx)),
                                )
                                .size_full(),
                            ),
                    )
                    .child(self.inspector(cx)),
            )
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
