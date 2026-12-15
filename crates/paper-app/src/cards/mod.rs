//! The paper cards of the library tab, in justified rows (`layout`).

pub mod layout;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use paper_engine::{ItemRow, LookupStatus};

use crate::theme::metrics;

/// Spike stand-in: the engine stores no figure shapes yet, and the fixture
/// library has no PDFs, so each paper gets one of the shapes seen in real
/// papers, picked from its id. `None` stands for a paper without a figure,
/// which shows its letter tile at 1:1.
fn figure_shape(item: &ItemRow) -> Option<f32> {
    const SHAPES: [Option<f32>; 7] = [
        Some(1.6),
        Some(2.4),
        Some(1.3),
        Some(0.8),
        Some(1.9),
        Some(1.1),
        None,
    ];
    let hash = item.id.bytes().fold(0u32, |hash, byte| {
        hash.wrapping_mul(31).wrapping_add(u32::from(byte))
    });
    SHAPES[hash as usize % SHAPES.len()]
}

/// The card's shape (width to height) for the layout.
pub fn shape(item: &ItemRow) -> f32 {
    figure_shape(item).unwrap_or(1.0)
}

/// One card: the figure well, then the title, the metadata, and the tag line.
pub fn card(item: &ItemRow, width: f32, height: f32, selected: bool, cx: &App) -> Div {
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
        .when(selected, |well| well.border_2().border_color(theme.primary))
        .child(if figure_shape(item).is_some() {
            figure_stand_in(width, height)
        } else {
            letter_tile(item, cx)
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
        .child(well)
        .child(
            div()
                .px(px(2.))
                .h(px(34.))
                .overflow_hidden()
                .font_family(metrics::TITLE_FONT)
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

/// A white page region where the cached figure preview will go.
fn figure_stand_in(width: f32, height: f32) -> Div {
    div()
        .w(px(width * 0.86))
        .h(px(height * 0.86))
        .bg(gpui_kit::white())
        .rounded(px(2.))
        .shadow_sm()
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
        .font_family(metrics::TITLE_FONT)
        .text_size(px(24.))
        .flex()
        .items_center()
        .justify_center()
        .child(letter)
}
