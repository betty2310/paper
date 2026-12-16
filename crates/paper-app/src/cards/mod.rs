//! The papers of the library tab: cards in justified rows (`layout`) for
//! the grid, and one line per paper for the list.

pub mod layout;

use std::sync::Arc;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use paper_engine::{ItemRow, LookupStatus};

use crate::previews::{Previews, UNKNOWN_SHAPE};
use crate::theme::metrics;

/// The card's shape (width to height) for the layout: its picture's shape,
/// or 1:1 for the letter tile of a paper without a PDF.
pub fn shape(item: &ItemRow, previews: &Previews) -> f32 {
    match item.pdf_id.as_deref() {
        Some(id) => previews.shape(id).unwrap_or(UNKNOWN_SHAPE),
        None => 1.0,
    }
}

/// One card: the figure well, then the title, the metadata, and the tag line.
pub fn card(
    item: &ItemRow,
    picture: Option<Arc<RenderImage>>,
    width: f32,
    height: f32,
    selected: bool,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let identified = item.lookup_status == LookupStatus::Done;
    let well = div()
        .relative()
        .w(px(width))
        .h(px(height))
        .rounded(metrics::CARD_RADIUS)
        .bg(theme.muted)
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .when(item.has_pdf, |well| {
            // Figures are drawn on white, as on the page.
            well.bg(gpui_kit::white())
                .p(metrics::CARD_INSET)
                .border_1()
                .border_color(theme.border)
        })
        .when_some(picture, |well, picture| {
            well.child(img(picture).size_full().object_fit(ObjectFit::Contain))
        })
        .when(!item.has_pdf, |well| well.child(letter_tile(item, cx)))
        .when_some(read_share(item), |well, share| {
            well.child(
                div()
                    .absolute()
                    .left_0()
                    .bottom_0()
                    .h(px(3.))
                    .w(relative(share))
                    .bg(theme.primary),
            )
        });
    let meta = if identified {
        [
            Some(item.authors.clone()),
            item.journal.clone(),
            item.year.map(|year| year.to_string()),
        ]
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
    } else {
        "Not identified. Add its DOI.".to_string()
    };
    div()
        .w(px(width))
        .flex_none()
        .flex()
        .flex_col()
        .gap(px(4.))
        .child(
            // The ring sits outside the well, so it shows on white figures
            // in Dark Mode too.
            div().relative().child(well).when(selected, |frame| {
                frame.child(
                    div()
                        .absolute()
                        .top(-metrics::RING_GAP)
                        .left(-metrics::RING_GAP)
                        .right(-metrics::RING_GAP)
                        .bottom(-metrics::RING_GAP)
                        .rounded(metrics::CARD_RADIUS + metrics::RING_GAP)
                        .border_2()
                        .border_color(theme.primary),
                )
            }),
        )
        .child(
            div()
                .px(px(2.))
                .h(px(34.))
                .overflow_hidden()
                .font_family(crate::theme::title_font(cx))
                .text_size(px(13.))
                .line_height(px(17.))
                .line_clamp(2)
                .text_ellipsis()
                .text_color(if identified {
                    theme.foreground
                } else {
                    theme.muted_foreground
                })
                .child(if item.favorite {
                    format!("★ {}", item.title)
                } else {
                    item.title.clone()
                }),
        )
        .child(
            div()
                .px(px(2.))
                .h(px(15.))
                .text_size(px(11.))
                .line_height(px(15.))
                .text_color(theme.muted_foreground)
                .truncate()
                .child(meta),
        )
}

/// One line of the list view: the title, then the authors, the journal, and
/// the year in columns.
pub fn list_row(item: &ItemRow, selected: bool, cx: &App) -> Div {
    let theme = cx.theme();
    let identified = item.lookup_status == LookupStatus::Done;
    let muted = theme.muted_foreground;
    let column = |width: Pixels, text: Option<String>| {
        div()
            .flex_none()
            .w(width)
            .truncate()
            .text_size(px(12.))
            .text_color(muted)
            .child(text.unwrap_or_default())
    };
    let (authors, journal) = if identified {
        (Some(item.authors.clone()), item.journal.clone())
    } else {
        (Some("Not identified".to_string()), None)
    };
    // `uniform_list` lays each row out on its own, so only a full width
    // lines the columns up from row to row.
    div()
        .w_full()
        .h(metrics::LIST_ROW_HEIGHT)
        .px(px(10.))
        .flex()
        .items_center()
        .gap(px(12.))
        .rounded(px(6.))
        .when(selected, |row| row.bg(theme.list_active))
        .when(!selected, |row| row.hover(|row| row.bg(theme.list_hover)))
        .child(
            Icon::new(if item.has_pdf {
                Lucide::FileText
            } else {
                Lucide::FileX
            })
            .size(metrics::ICON_SIZE)
            .text_color(muted),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_family(crate::theme::title_font(cx))
                .text_size(px(13.))
                .text_color(if identified { theme.foreground } else { muted })
                .child(if item.favorite {
                    format!("★ {}", item.title)
                } else {
                    item.title.clone()
                }),
        )
        .child(column(metrics::LIST_AUTHORS_WIDTH, authors))
        .child(column(metrics::LIST_JOURNAL_WIDTH, journal))
        .child(
            column(
                metrics::LIST_YEAR_WIDTH,
                item.year.map(|year| year.to_string()),
            )
            .text_right(),
        )
}

/// How far the paper was read, from 0 to 1, once it was opened.
fn read_share(item: &ItemRow) -> Option<f32> {
    let (page, count) = (item.last_page?, item.page_count?);
    (count > 1).then(|| (page as f32 / (count - 1) as f32).clamp(0., 1.))
}

fn letter_tile(item: &ItemRow, cx: &App) -> Div {
    let letter = item
        .title
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_default();
    let theme = cx.theme();
    div()
        .size(px(48.))
        .rounded(px(10.))
        .bg(theme.primary.opacity(0.14))
        .text_color(theme.primary)
        .font_family(crate::theme::title_font(cx))
        .text_size(px(24.))
        .flex()
        .items_center()
        .justify_center()
        .child(letter)
}
