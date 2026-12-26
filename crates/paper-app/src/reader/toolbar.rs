//! The reader's controls: one capsule floating over the top of the pages, so
//! the pages keep the whole height of the tab. It holds Back and Forward once
//! there is somewhere to go, the page number (a field: type a page and press
//! Return), the zoom, Pin a Box, Add Text Box, and Find.
//!
//! Find is a magnifier until ⌘F or a click opens it. Then the capsule grows,
//! and the magnifier's square widens into the search field's well, followed
//! by the match count, Previous, Next, and Done. Escape, Done, or leaving
//! the field empty shrinks the capsule back; the text stays for next time.

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{AddTextBox, FindNext, FindPrevious, GoBack, GoForward, PinBox, Reader};
use crate::Find;
use crate::theme::{TypeScale as _, metrics};

/// How Find grows and shrinks: a critically damped spring, which settles in
/// about 150 ms without overshoot and turns back smoothly when Find closes
/// before it has opened all the way.
const GROW: SpringConfig = SpringConfig::new(1200., 69.3, 1.);

/// The capsule's widest parts, rounded up: when the reader less the margins
/// beside the capsule is narrower, the zoom steps aside, then Pin a Box and
/// Add Text Box.
/// With Find open all go at once, and in a narrower reader still the
/// history and the page.
const CLOSED_WIDTH: f32 = 364.;
const CLOSED_WIDTH_WITHOUT_ZOOM: f32 = 254.;
const OPEN_WIDTH: f32 = 640.;
const OPEN_WIDTH_WITHOUT_ZOOM: f32 = 480.;
/// What Find takes besides its field: the capsule's padding and border,
/// and Previous, Next, and Done.
const FIND_CHROME: f32 = 100.;

/// In a narrower search field the match count is numbers only, so the text
/// has room.
const SHORT_COUNT_WIDTH: Pixels = px(200.);

/// The capsule's strength in the pane of a split that is not in use.
const INACTIVE_OPACITY: f32 = 0.6;

/// The capsule's text fields. They need a window, which the tab does not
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
            let search_changed = cx.subscribe_in(
                &search,
                window,
                |this, search, event, window, cx| match event {
                    InputEvent::Change => {
                        let query = search.read(cx).value().to_string();
                        this.set_query(query, cx);
                    }
                    InputEvent::PressEnter { shift, .. } => this.find_next(!shift, cx),
                    // A click on the field while it shrinks opens it again.
                    InputEvent::Focus => this.open_find(cx),
                    // Left empty for another part of the window, Find closes.
                    // Switching to another app keeps it.
                    InputEvent::Blur
                        if window.is_window_active()
                            && search.read(cx).value().trim().is_empty() =>
                    {
                        this.close_find(cx)
                    }
                    _ => {}
                },
            );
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

    /// Find (⌘F): opens Find, and the search field with its text selected.
    pub fn focus_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (_, search) = self.fields(window, cx);
        self.open_find(cx);
        search.update(cx, |search, cx| {
            search.focus(window, cx);
            search.select_all(window, cx);
        });
    }

    /// Opens Find and searches again for the text it kept.
    pub(super) fn open_find(&mut self, cx: &mut Context<Self>) {
        if self.finding {
            return;
        }
        self.finding = true;
        if let Some(fields) = &self.fields {
            let query = fields.search.read(cx).value().to_string();
            self.set_query(query, cx);
        }
        cx.notify();
    }

    /// Closes Find: the marks go, and the text stays for next time.
    fn close_find(&mut self, cx: &mut Context<Self>) {
        if self.finding {
            self.finding = false;
            self.clear_search(cx);
        }
    }

    /// Escape in the reader: ends Pin a Box or Add Text Box, then typing in
    /// a text box, then leaves the page field, then closes Find, then clears
    /// the selection.
    pub(super) fn dismiss(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.stop_pinning(cx) {
            return;
        }
        if self.text_edit.is_some() {
            self.close_text(cx);
            window.focus(&self.focus, cx);
            return;
        }
        let (page, _) = self.fields(window, cx);
        if page.read(cx).focus_handle(cx).is_focused(window) {
            window.focus(&self.focus, cx);
            cx.notify();
        } else if self.finding {
            self.close_find(cx);
            window.focus(&self.focus, cx);
        } else {
            self.clear_marks(cx);
        }
    }

    /// The capsule, centered over the top of the pages.
    pub(super) fn controls(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let (page, search) = self.fields(window, cx);
        // Unless the user is typing in it, the page field follows the
        // scrolling.
        let number = (self.current_page() + 1).to_string();
        let page_focused = page.read(cx).focus_handle(cx).is_focused(window);
        if !page_focused && page.read(cx).value().as_ref() != number {
            page.update(cx, |page, cx| page.set_value(number, window, cx));
        }
        let search_focused = search.read(cx).focus_handle(cx).is_focused(window);
        let room = self.width - 2. * f32::from(metrics::CONTROLS_INSET);
        let (show_zoom, show_page) = match self.finding {
            false => (room >= CLOSED_WIDTH, true),
            // Go to Page (⌥⌘G) brings the page field back.
            true => (
                room >= OPEN_WIDTH,
                room >= OPEN_WIDTH_WITHOUT_ZOOM || page_focused,
            ),
        };
        let show_pin = match self.finding {
            false => room >= CLOSED_WIDTH_WITHOUT_ZOOM,
            true => show_zoom,
        };
        let field_width = px((room - FIND_CHROME).min(f32::from(metrics::SEARCH_FIELD_WIDTH)))
            .max(metrics::SEARCH_FIELD_MIN_WIDTH);
        let has_history = self.history.can_go_back() || self.history.can_go_forward();
        let theme = cx.theme();
        let (muted, border) = (theme.muted_foreground, theme.border);
        let divider = || {
            div()
                .flex_none()
                .w(px(1.))
                .h(metrics::SEPARATOR_HEIGHT)
                .mx(metrics::SNUG)
                .bg(border)
        };
        let capsule = div()
            .id("reader-controls")
            // Scrolling over the capsule still scrolls the pages.
            .block_mouse_except_scroll()
            .flex_none()
            .h(metrics::CONTROLS_HEIGHT)
            .px(metrics::CONTROLS_PADDING)
            .flex()
            .items_center()
            .gap(metrics::HAIR)
            .rounded_full()
            .bg(crate::theme::raised(cx))
            .border_1()
            .border_color(border.opacity(0.7))
            .shadow_md()
            .text_small()
            .text_color(muted)
            .when(has_history && show_page, |capsule| {
                capsule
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
            })
            .when(show_page, |capsule| {
                capsule
                    .child(
                        well(page_focused, cx)
                            .w(metrics::PAGE_FIELD_WIDTH)
                            .child(field(&page, "Page").text_small()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .pl(metrics::TIGHT)
                            .pr(metrics::HAIR)
                            .whitespace_nowrap()
                            .child(format!("of {}", self.page_count())),
                    )
                    .child(divider())
            })
            .when(show_zoom, |capsule| {
                capsule
                    .child(
                        Button::new("zoom-out")
                            .tooltip("Zoom Out")
                            .ghost()
                            .small()
                            .icon(IconName::Minus)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.zoom_by(1. / metrics::ZOOM_STEP, cx)
                            })),
                    )
                    .child(
                        div()
                            .id("zoom")
                            .role(Role::Button)
                            .aria_label("Fit Width")
                            .flex_none()
                            .min_w(px(44.))
                            .h(metrics::CONTROL_SIZE)
                            .rounded(cx.theme().radius)
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|zoom| zoom.bg(cx.theme().muted))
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
                            .on_click(
                                cx.listener(|this, _, _, cx| this.zoom_by(metrics::ZOOM_STEP, cx)),
                            ),
                    )
                    .child(divider())
            })
            .when(show_pin, |capsule| {
                let main_key = if cfg!(target_os = "macos") {
                    "⌘"
                } else {
                    "Ctrl"
                };
                capsule
                    .child(
                        Button::new("pin-box")
                            .ghost()
                            .small()
                            .icon(Icon::new(Lucide::Pin))
                            .selected(self.pinning)
                            .tooltip_with_action(
                                format!("Pin a Box (or {main_key}-drag on a page)"),
                                &PinBox,
                                None,
                            )
                            .on_click(
                                cx.listener(|this, _, window, cx| this.toggle_pinning(window, cx)),
                            ),
                    )
                    .child(
                        Button::new("add-text-box")
                            .ghost()
                            .small()
                            .icon(Icon::new(Lucide::Type))
                            .selected(self.adding_text)
                            .tooltip_with_action("Add Text Box", &AddTextBox, None)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_adding_text(window, cx)
                            })),
                    )
            })
            .child(self.find(&search, search_focused, field_width, window, cx));
        div()
            .absolute()
            .top(metrics::CONTROLS_INSET)
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(
                // Beside the pane in use, the other pane's controls step
                // back. The surface stays, so the page does not show through.
                div()
                    .rounded_full()
                    .bg(crate::theme::raised(cx))
                    .child(capsule.when(!self.pane.active, |capsule| {
                        capsule
                            .opacity(INACTIVE_OPACITY)
                            .hover(|capsule| capsule.opacity(1.))
                    })),
            )
    }

    /// Find: the magnifier, and when open, the search field, the match
    /// count, Previous, Next, and Done. One spring drives its width and
    /// how much of the open parts shows.
    fn find(
        &self,
        search: &Entity<InputState>,
        focused: bool,
        field_width: Pixels,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let (well_color, ring, radius) = (theme.muted, theme.ring, theme.radius);
        let (muted, icon_color) = (theme.muted_foreground, theme.secondary_foreground);
        let size = metrics::CONTROL_SIZE.to_pixels(window.rem_size());
        let open = self.finding;
        // Room for the words too, or only for the numbers.
        let words = field_width >= SHORT_COUNT_WIDTH;
        let count = match (&self.search, self.search.query.trim().is_empty()) {
            (_, true) => None,
            (search, _) if search.reading => {
                Some(if words { "Searching…" } else { "…" }.to_string())
            }
            (search, _) if search.matches.is_empty() => {
                Some(if words { "No matches" } else { "0" }.to_string())
            }
            (search, _) => Some(format!(
                "{}{}{}",
                search.current.map_or(0, |at| at + 1),
                if words { " of " } else { "/" },
                search.matches.len()
            )),
        };
        let has_matches = !self.search.matches.is_empty();
        let magnifier = div()
            .id("find")
            .role(Role::Button)
            .aria_label("Find")
            .flex_none()
            .size(size)
            .flex()
            .items_center()
            .justify_center()
            .rounded(radius)
            .cursor_pointer()
            .hover(|magnifier| magnifier.bg(well_color))
            .when(!open, |magnifier| {
                magnifier.tooltip(|window, cx| {
                    Tooltip::new("Find").action(&Find, None).build(window, cx)
                })
            })
            .on_click(cx.listener(|this, _, window, cx| this.focus_search(window, cx)))
            .child(Icon::new(IconName::Search).small().text_color(icon_color))
            .test_support()
            .into_any_element();
        let input = field(search, "Find in Document")
            .w(field_width - size)
            .when_some(count, |input, count| {
                input.suffix(
                    div()
                        .id("matches")
                        .role(Role::Status)
                        .whitespace_nowrap()
                        .text_small()
                        .text_color(muted)
                        .child(count),
                )
            })
            .into_any_element();
        let buttons = div()
            .flex()
            .items_center()
            .gap(metrics::HAIR)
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
            .child(
                Button::new("done-finding")
                    .ghost()
                    .small()
                    .icon(IconName::Close)
                    .tooltip("Done")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_find(cx);
                        window.focus(&this.focus, cx);
                    })),
            )
            .into_any_element();
        // Previous, Next, and Done, and the gaps before and between them.
        let buttons_width = size * 3. + metrics::HAIR * 3.;
        let phase = AnimationPhase(if open { 1. } else { 0. });
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(metrics::HAIR)
            .h(size)
            .overflow_hidden()
            .with_spring(
                "find-grow",
                SpringAnimation::new(GROW).to(phase),
                move |find, phase| {
                    let width = |from: Pixels, to: Pixels| from + (to - from) * phase.0;
                    let shown = phase.0.clamp(0., 1.);
                    // The magnifier's square is the well, which widens as
                    // the field fades in.
                    let mut well = div()
                        .relative()
                        .flex_none()
                        .flex()
                        .items_center()
                        .h(size)
                        .w(width(size, field_width))
                        .overflow_hidden()
                        .rounded(radius)
                        .bg(well_color.opacity(shown))
                        .child(magnifier);
                    let mut find = find.w(width(size, field_width + buttons_width));
                    // Shrunk all the way, only the magnifier is left.
                    if shown > 0. {
                        well = well.child(div().flex_none().opacity(shown).child(input));
                    }
                    if focused {
                        well = well.child(
                            div()
                                .absolute()
                                .inset_0()
                                .rounded(radius)
                                .border_1()
                                .border_color(ring.opacity(shown)),
                        );
                    }
                    find = find.child(well);
                    if shown > 0. {
                        find = find.child(div().flex_none().opacity(shown).child(buttons));
                    }
                    find
                },
            )
    }
}

/// A quiet well for a field in the capsule, with the focus ring on it.
fn well(focused: bool, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .relative()
        .flex_none()
        .flex()
        .items_center()
        .h(metrics::CONTROL_SIZE)
        .rounded(theme.radius)
        .bg(theme.muted)
        .when(focused, |well| {
            well.child(
                div()
                    .absolute()
                    .inset_0()
                    .rounded(theme.radius)
                    .border_1()
                    .border_color(theme.ring),
            )
        })
}

/// A capsule field: no frame of its own, since its well is the frame.
fn field(state: &Entity<InputState>, label: &'static str) -> Input {
    Input::new(state)
        .small()
        .appearance(false)
        .aria_label(label)
        .pl(metrics::SNUG)
        .pr(metrics::GAP)
}
