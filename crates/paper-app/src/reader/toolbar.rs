//! The reader's toolbar, at the top of the tab: Back and Forward, the page
//! number (a field: type a page and press Return), the zoom, and Find.

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{FindNext, FindPrevious, GoBack, GoForward, Reader};
use crate::theme::metrics;

/// The toolbar's text fields. They need a window, which the tab does not
/// have when it is made, so the first render makes them.
pub struct Fields {
    pub page: Entity<InputState>,
    pub search: Entity<InputState>,
    _subscriptions: [Subscription; 2],
}

impl Reader {
    /// The fields, made on the first call.
    pub(super) fn fields(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (Entity<InputState>, Entity<InputState>) {
        let fields = self.fields.get_or_insert_with(|| {
            let page = cx.new(|cx| InputState::new(window, cx));
            let search = cx.new(|cx| InputState::new(window, cx).placeholder("Find"));
            let page_changed = cx.subscribe_in(&page, window, |this, page, event, window, cx| {
                match event {
                    InputEvent::PressEnter { .. } => {
                        let typed = page.read(cx).value().trim().parse::<usize>();
                        if let Ok(number) = typed
                            && (1..=this.page_count()).contains(&number)
                        {
                            this.go_to_page(number - 1, cx);
                        }
                        window.focus(&this.focus, cx);
                    }
                    // The field shows the page on screen again.
                    InputEvent::Blur => cx.notify(),
                    _ => {}
                }
            });
            let search_changed =
                cx.subscribe_in(&search, window, |this, search, event, _, cx| match event {
                    InputEvent::Change => {
                        let query = search.read(cx).value().to_string();
                        this.set_query(query, cx);
                    }
                    InputEvent::PressEnter { shift, .. } => this.find_next(!shift, cx),
                    _ => {}
                });
            Fields {
                page,
                search,
                _subscriptions: [page_changed, search_changed],
            }
        });
        (fields.page.clone(), fields.search.clone())
    }

    /// Go to Page (⌥⌘G): the page field, its number selected.
    pub fn focus_page_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (page, _) = self.fields(window, cx);
        page.update(cx, |page, cx| {
            page.focus(window, cx);
            page.select_all(window, cx);
        });
    }

    /// Find (⌘F): the search field, its query selected.
    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (_, search) = self.fields(window, cx);
        search.update(cx, |search, cx| {
            search.focus(window, cx);
            search.select_all(window, cx);
        });
    }

    /// Escape in the reader: leaves the page field, then ends the search,
    /// then clears the selection.
    pub(super) fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (page, search) = self.fields(window, cx);
        if page.read(cx).focus_handle(cx).is_focused(window) {
            window.focus(&self.focus, cx);
            cx.notify();
        } else if !self.search.query.is_empty() {
            search.update(cx, |search, cx| search.set_value("", window, cx));
            self.clear_search(cx);
            window.focus(&self.focus, cx);
        } else {
            self.clear_marks(cx);
        }
    }

    pub(super) fn toolbar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let (page, search) = self.fields(window, cx);
        // Unless the user is typing in it, the page field follows the
        // scrolling.
        let number = (self.current_page() + 1).to_string();
        if !page.read(cx).focus_handle(cx).is_focused(window)
            && page.read(cx).value().as_ref() != number
        {
            page.update(cx, |page, cx| page.set_value(number, window, cx));
        }
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let divider = || div().w(px(1.)).h(px(16.)).mx(px(6.)).bg(theme.border);
        let count = match (&self.search, self.search.query.trim().is_empty()) {
            (_, true) => None,
            (search, _) if search.reading => Some("Searching…".to_string()),
            (search, _) if search.matches.is_empty() => Some("No matches".to_string()),
            (search, _) => Some(format!(
                "{} of {}",
                search.current.map_or(0, |at| at + 1),
                search.matches.len()
            )),
        };
        let has_matches = !self.search.matches.is_empty();
        div()
            .h(metrics::TOOLBAR_HEIGHT)
            .flex_none()
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(2.))
            .bg(theme.background)
            .border_b_1()
            .border_color(theme.border)
            .text_size(px(12.))
            .text_color(muted)
            .child(
                Button::new("back")
                    .ghost()
                    .small()
                    .icon(IconName::ArrowLeft)
                    .tooltip_with_action("Back", &GoBack, None)
                    .disabled(!self.history.can_go_back())
                    .on_click(cx.listener(|this, _, _, cx| this.go_back(cx))),
            )
            .child(
                Button::new("forward")
                    .ghost()
                    .small()
                    .icon(IconName::ArrowRight)
                    .tooltip_with_action("Forward", &GoForward, None)
                    .disabled(!self.history.can_go_forward())
                    .on_click(cx.listener(|this, _, _, cx| this.go_forward(cx))),
            )
            .child(divider())
            .child(
                div()
                    .w(metrics::PAGE_FIELD_WIDTH)
                    .child(Input::new(&page).small().aria_label("Page")),
            )
            .child(
                div()
                    .pl(px(6.))
                    .whitespace_nowrap()
                    .child(format!("of {}", self.page_count())),
            )
            .child(div().flex_1())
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
                    .min_w(px(44.))
                    .h(px(24.))
                    .rounded(px(4.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|zoom| zoom.bg(theme.muted))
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
            .child(divider())
            .child(
                div().w(metrics::SEARCH_FIELD_WIDTH).child(
                    Input::new(&search)
                        .small()
                        .cleanable(true)
                        .aria_label("Find in Document")
                        .prefix(Icon::new(IconName::Search).size_3().text_color(muted))
                        // Inside the field, so the toolbar does not shift
                        // when the count shows.
                        .when_some(count, |field, count| {
                            field.suffix(
                                div()
                                    .id("matches")
                                    .role(Role::Status)
                                    .whitespace_nowrap()
                                    .text_size(px(11.))
                                    .text_color(muted)
                                    .child(count),
                            )
                        }),
                ),
            )
            .child(
                Button::new("previous-match")
                    .ghost()
                    .small()
                    .icon(IconName::ChevronUp)
                    .tooltip_with_action("Previous Match", &FindPrevious, None)
                    .disabled(!has_matches)
                    .on_click(cx.listener(|this, _, _, cx| this.find_next(false, cx))),
            )
            .child(
                Button::new("next-match")
                    .ghost()
                    .small()
                    .icon(IconName::ChevronDown)
                    .tooltip_with_action("Next Match", &FindNext, None)
                    .disabled(!has_matches)
                    .on_click(cx.listener(|this, _, _, cx| this.find_next(true, cx))),
            )
    }
}
