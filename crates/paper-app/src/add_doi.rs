//! Add Paper by DOI: a field for a DOI, a doi.org link, or an arXiv ID, and
//! under it the work's card, the same card a DOI printed in a PDF gets.
//! Return adds the work; the card's own Add to Library adds it and keeps the
//! popup open.
//!
//! Like the command palette, the popup knows nothing of the window's layout.
//! The workspace draws it over the window and acts on its [`AddDoiEvent`]s.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::input::{Escape, Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use paper_engine::Identifier;

use crate::OpenSelected;
use crate::reader::CardTrail;
use crate::theme::metrics;
use crate::works::{self, Card, CardAction};

/// How long the text must stay the same before its card loads, so typing a
/// DOI by hand does not look up each prefix of it.
const SETTLE: Duration = Duration::from_millis(350);

pub enum AddDoiEvent {
    /// Add the work, and close the popup.
    Add(Identifier),
    Dismissed,
}

pub struct AddDoi {
    input: Entity<InputState>,
    /// What the field names now, and what the card shows once the text has
    /// settled.
    typed: Option<Identifier>,
    shown: Option<Identifier>,
    trail: CardTrail,
    settle: Option<Task<()>>,
    _input_events: Subscription,
}

impl EventEmitter<AddDoiEvent> for AddDoi {}

impl AddDoi {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder("DOI, doi.org link, or arXiv ID"));
        input.update(cx, |input, cx| input.focus(window, cx));
        let input_events =
            cx.subscribe(&input, |this, input, event: &InputEvent, cx| match event {
                InputEvent::Change => {
                    let text = input.read(cx).value();
                    this.set_text(&text, cx);
                }
                InputEvent::PressEnter { .. } => this.confirm(cx),
                _ => {}
            });
        Self {
            input,
            typed: None,
            shown: None,
            trail: CardTrail::default(),
            settle: None,
            _input_events: input_events,
        }
    }

    fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let typed = Identifier::parse(text);
        if typed == self.typed {
            return;
        }
        self.typed = typed.clone();
        if typed.is_none() {
            self.settle = None;
            self.shown = None;
            self.trail = CardTrail::default();
            cx.notify();
            return;
        }
        self.settle = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            this.update(cx, |this, cx| {
                this.shown = typed;
                this.trail = CardTrail::default();
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    /// Return adds the work the card shows, or the one typed while its card
    /// has not loaded yet.
    fn confirm(&mut self, cx: &mut Context<Self>) {
        let identifier = self.trail.works.last().cloned().or(self.typed.clone());
        if let Some(identifier) = identifier {
            cx.emit(AddDoiEvent::Add(identifier));
        }
    }
}

impl Render for AddDoi {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let text_empty = self.input.read(cx).value().trim().is_empty();
        let card = self.shown.clone().map(|typed| {
            let this = cx.entity().downgrade();
            let on: works::CardHandler = Rc::new(move |action: CardAction, _, cx: &mut App| {
                this.update(cx, |this, cx| {
                    this.trail.apply(&action);
                    cx.notify();
                })
                .ok();
            });
            let card = Card {
                reference: None,
                show_entry: false,
                identifier: Some(self.trail.works.last().cloned().unwrap_or(typed)),
                can_back: !self.trail.works.is_empty(),
                related_open: self.trail.related,
                searching: false,
                can_reveal: false,
                labels: true,
            };
            works::card(card, false, on, cx)
        });
        let theme = cx.theme();
        let (muted, border, popover) = (theme.muted_foreground, theme.border, theme.popover);
        // The hint while there is no card: what to type, or why the text is
        // not one yet.
        let hint = match (&card, &self.typed) {
            (Some(_), _) => None,
            (None, Some(_)) => Some("Looking up this work…"),
            (None, None) if text_empty => Some("Paste a DOI, a doi.org link, or an arXiv ID."),
            (None, None) => Some("Not a DOI or an arXiv ID."),
        };
        // The whole window: a click outside the panel closes the popup and
        // reaches nothing under it.
        div()
            .id("add-doi")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .flex_col()
            .items_center()
            .pt(metrics::PALETTE_TOP)
            // Escape closes the popup at once, also with text in the field.
            .capture_action(cx.listener(|_, _: &Escape, _, cx| {
                cx.stop_propagation();
                cx.emit(AddDoiEvent::Dismissed);
            }))
            // The app binds enter to OpenSelected; here it adds the work.
            .capture_action(cx.listener(|this, _: &OpenSelected, _, cx| {
                cx.stop_propagation();
                this.confirm(cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.emit(AddDoiEvent::Dismissed)),
            )
            .child(
                div()
                    .id("add-doi-panel")
                    .w(metrics::ADD_DOI_WIDTH)
                    .max_w(relative(0.9))
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .p(px(12.))
                    .rounded(metrics::PALETTE_RADIUS)
                    .bg(popover)
                    .border_1()
                    .border_color(border)
                    .shadow_xl()
                    .role(Role::Dialog)
                    .aria_label("Add Paper by DOI")
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        Input::new(&self.input)
                            .large()
                            .cleanable(true)
                            .aria_label("DOI, doi.org link, or arXiv ID")
                            .prefix(Icon::new(IconName::Plus).size_4().text_color(muted)),
                    )
                    .when_some(hint, |panel, hint| {
                        panel.child(
                            div()
                                .px(px(2.))
                                .text_size(px(12.))
                                .text_color(muted)
                                .child(hint),
                        )
                    })
                    .when_some(card, |panel, card| {
                        panel
                            .child(div().h(px(1.)).bg(border))
                            .child(card.px(px(2.)))
                    }),
            )
    }
}
