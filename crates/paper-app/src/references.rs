//! The References panel of a reader tab's sidebar: the works the open paper
//! cites, in print order. A row shows the cited work's title, or the entry
//! as printed, and its DOI; a click opens the work's card under the row.

use std::rc::Rc;

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use paper_engine::ReferenceSource;

use crate::reader::{Reader, ReferenceList};
use crate::theme::{TypeScale as _, metrics};
use crate::works::{self, Card, CardHandler};

/// The panel's body under the sidebar's mode buttons. It fills the
/// sidebar's width and scrolls with it.
pub fn panel(reader: &Entity<Reader>, _window: &mut Window, cx: &mut App) -> AnyElement {
    let theme = cx.theme();
    let (muted, link, hover, active) = (
        theme.muted_foreground,
        theme.link,
        theme.list_hover,
        theme.list_active,
    );
    let (background, border) = (theme.background, theme.border);
    let note = |text: &'static str| {
        div()
            .px(metrics::PADDING)
            .text_small()
            .text_color(muted)
            .child(text)
            .into_any_element()
    };
    let state = reader.read(cx);
    let references = match state.references() {
        ReferenceList::Reading => return note("Reading the references…"),
        ReferenceList::Missing => return note("This PDF has no references section."),
        ReferenceList::Read(references) if references.references.is_empty() => {
            return note("This PDF has no references section.");
        }
        ReferenceList::Read(references) => references.clone(),
    };
    let open = state.panel_entry.clone();
    let searching: Vec<bool> = (0..references.references.len())
        .map(|index| state.is_searching(index))
        .collect();
    let linked = references
        .references
        .iter()
        .filter(|reference| works::reference_identifier(reference).is_some())
        .count();
    let works = works::works(cx);

    let mut list = div().flex().flex_col().child(
        div()
            .px(metrics::PADDING)
            .pb(metrics::GAP)
            .text_small()
            .text_color(muted)
            .child(format!(
                "{} references · {linked} linked",
                references.references.len()
            )),
    );
    for (index, reference) in references.references.iter().enumerate() {
        let identifier = works::reference_identifier(reference);
        let in_library = reference.item_id.is_some()
            || identifier
                .as_ref()
                .is_some_and(|identifier| works.read(cx).added_item(identifier).is_some());
        let is_open = open.as_ref().is_some_and(|(open, _)| *open == index);
        let title = reference
            .title
            .clone()
            .unwrap_or_else(|| reference.text.clone());
        let detail = if in_library {
            "In your library".to_string()
        } else if let Some(identifier) = &identifier {
            identifier.to_string()
        } else if searching[index] {
            "Looking up…".to_string()
        } else if reference.found_by == ReferenceSource::Unresolved {
            "No link found".to_string()
        } else {
            reference.url.clone().unwrap_or_default()
        };
        let number = reference
            .number
            .map_or_else(|| "•".to_string(), |number| number.to_string());
        let row_reader = reader.clone();
        list = list.child(
            div()
                .id(("reference", index))
                .role(Role::Button)
                .aria_label(format!("Reference {number}"))
                .flex()
                .items_start()
                .gap(metrics::GAP)
                .mx(metrics::GAP)
                .px(metrics::GAP)
                .py(metrics::SNUG)
                .rounded(metrics::RADIUS)
                .cursor_pointer()
                .when(is_open, |row| row.bg(active))
                .when(!is_open, |row| row.hover(|row| row.bg(hover)))
                .child(
                    div()
                        .w(px(18.))
                        .flex_none()
                        .flex()
                        .justify_end()
                        .text_small()
                        .text_color(muted)
                        .child(number),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(metrics::HAIR)
                        .child(
                            div()
                                .text_small()
                                .line_clamp(if reference.title.is_some() { 2 } else { 3 })
                                .text_ellipsis()
                                .child(title),
                        )
                        .when(!detail.is_empty(), |text| {
                            text.child(
                                div()
                                    .text_small()
                                    .text_color(if in_library { link } else { muted })
                                    .truncate()
                                    .child(detail),
                            )
                        }),
                )
                .on_click(move |_, _, cx| {
                    row_reader.update(cx, |reader, cx| reader.toggle_panel_entry(index, cx))
                })
                .test_support(),
        );
        let Some((_, trail)) = open.as_ref().filter(|_| is_open) else {
            continue;
        };
        let on_trail = !trail.works.is_empty();
        let card = Card {
            reference: (!on_trail).then_some(reference),
            show_entry: true,
            identifier: trail.works.last().cloned().or(identifier),
            can_back: on_trail,
            related_open: trail.related,
            searching: searching[index],
            can_reveal: !on_trail,
            labels: false,
        };
        let card_reader = reader.clone();
        let handler: CardHandler = Rc::new(move |action, _, cx| {
            card_reader.update(cx, |reader, cx| reader.panel_action(action, cx))
        });
        list = list.child(
            div()
                .mx(metrics::GAP)
                .mt(metrics::HAIR)
                .mb(metrics::GAP)
                .child(
                    works::card(card, false, handler, cx)
                        .p(metrics::INSET)
                        .rounded(metrics::CARD_RADIUS)
                        .bg(background)
                        .border_1()
                        .border_color(border),
                ),
        );
    }
    list.into_any_element()
}
