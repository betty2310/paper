//! The papers of the library tab: cards in justified rows (`layout`) for
//! the grid, and one line per paper for the list.

pub mod layout;

use std::sync::Arc;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{ActiveTheme as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use paper_engine::{ItemKind, ItemRow, LookupStatus};

use crate::previews::{Previews, UNKNOWN_SHAPE};
use crate::theme::{TypeScale as _, metrics};

/// The widest the labels after a title in the list view grow, so a paper
/// with many tags leaves the title room.
const LIST_LABELS_MAX_WIDTH: Pixels = px(240.);
/// How much faster than the title the labels shrink in the list view.
const LIST_LABELS_SHRINK: f32 = 100.;
/// The list row's leading padding, which holds the unread dot.
const LIST_DOT_GUTTER: Pixels = px(16.);
const UNREAD_DOT: Pixels = px(6.);

/// The card's shape (width to height) for the layout: its picture's shape,
/// or 1:1 for the letter tile of a paper without a PDF.
pub fn shape(item: &ItemRow, previews: &Previews) -> f32 {
    match item.pdf_id.as_deref() {
        Some(id) => previews.shape(id).unwrap_or(UNKNOWN_SHAPE),
        None => 1.0,
    }
}

/// The names of a paper's collections and tags, which the workspace looks
/// up from the item's ids.
#[derive(Default)]
pub struct Labels {
    pub collections: Vec<SharedString>,
    /// Each tag's name and its own color, if it has one.
    pub tags: Vec<(SharedString, Option<Hsla>)>,
}

impl Labels {
    fn is_empty(&self) -> bool {
        self.collections.is_empty() && self.tags.is_empty()
    }
}

/// One card: the figure well, then the title, the metadata, and the labels.
pub fn card(
    item: &ItemRow,
    labels: &Labels,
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
        .when(!item.has_pdf, |well| {
            // A PDF dropped on a paper without one is attached to it.
            let (tint, accent) = (theme.primary.opacity(0.12), theme.primary);
            well.child(letter_tile(item, cx))
                .drag_over::<ExternalPaths>(move |well, _, _, _| {
                    well.bg(tint).border_1().border_color(accent)
                })
        })
        .when_some(read_share(item), |well, share| {
            well.child(
                div()
                    .absolute()
                    .left_0()
                    .bottom_0()
                    .h(metrics::MARK_WIDTH)
                    .w(relative(share))
                    .bg(theme.primary),
            )
        });
    div()
        .w(px(width))
        .flex_none()
        .flex()
        .flex_col()
        .gap(metrics::TIGHT)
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
                .relative()
                .px(metrics::HAIR)
                .h(metrics::BODY_LINE * 2.)
                // The unread dot hangs in the gap beside the card, so the
                // text keeps its edge and the dot is not read as a tag's.
                .when(unread(item), |title| {
                    title.child(
                        unread_dot(cx)
                            .absolute()
                            .left(-metrics::GAP)
                            .top((metrics::BODY_LINE - UNREAD_DOT) / 2.),
                    )
                })
                .child(
                    div()
                        .size_full()
                        .overflow_hidden()
                        .font_family(crate::theme::title_font(cx))
                        .text_body()
                        .line_clamp(2)
                        .text_ellipsis()
                        .text_color(if identified {
                            theme.foreground
                        } else {
                            theme.muted_foreground
                        })
                        .child(title(item, cx)),
                ),
        )
        .child(
            div()
                .px(metrics::HAIR)
                .h(metrics::SMALL_LINE)
                .text_small()
                .text_color(theme.muted_foreground)
                .truncate()
                .child(meta_line(item)),
        )
        .when_some(folder_line(item, cx), |card, line| {
            card.child(line.px(metrics::HAIR).h(metrics::SMALL_LINE).text_small())
        })
        .when_some(labels_line(labels, cx), |card, line| {
            card.child(line.px(metrics::HAIR).h(metrics::SMALL_LINE).text_small())
        })
}

/// Where a document's file is on this computer, so two drafts of one name
/// tell apart. Papers leave it to the inspector.
fn folder(item: &ItemRow) -> Option<String> {
    if item.kind != ItemKind::Document {
        return None;
    }
    let original = std::path::PathBuf::from(item.pdf_original.as_ref()?);
    Some(crate::inspector::home_relative(original.parent()?))
}

/// The document's folder after a disk icon, losing its start when long,
/// since its end names the project.
fn folder_line(item: &ItemRow, cx: &App) -> Option<Div> {
    let folder = folder(item)?;
    let muted = cx.theme().muted_foreground;
    Some(
        div()
            .flex()
            .items_center()
            .gap(metrics::TIGHT)
            .min_w_0()
            .text_color(muted)
            .child(
                Icon::new(Lucide::HardDrive)
                    .size(metrics::ICON_SMALL)
                    .flex_none()
                    .text_color(muted),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis_start()
                    .child(folder),
            ),
    )
}

/// The line under a title: the authors, the journal, and the year, or what
/// Paper is doing about them.
pub fn meta_line(item: &ItemRow) -> String {
    if item.lookup_status != LookupStatus::Done {
        return status_line(item, false).to_string();
    }
    [
        Some(item.authors.clone()),
        venue(item),
        item.year.map(|year| year.to_string()),
    ]
    .into_iter()
    .flatten()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" · ")
}

/// The journal, or "Document" for a PDF the user keeps that has none.
fn venue(item: &ItemRow) -> Option<String> {
    item.journal
        .clone()
        .or_else(|| (item.kind == ItemKind::Document).then(|| "Document".to_string()))
}

/// What a paper that has no details yet says in place of its authors, in
/// a sentence on a card or `short` in the list's authors column.
fn status_line(item: &ItemRow, short: bool) -> &'static str {
    match (item.lookup_status, item.doi.is_some(), short) {
        (LookupStatus::Pending, _, false) => "Looking up details\u{2026}",
        (LookupStatus::Pending, _, true) => "Looking up\u{2026}",
        (_, true, false) => "Lookup failed. Retry it.",
        (_, true, true) => "Lookup failed",
        (_, false, false) => "Not identified. Add its DOI.",
        (_, false, true) => "Not identified",
    }
}

/// The title, after an accent star when the paper is a favorite.
fn title(item: &ItemRow, cx: &App) -> StyledText {
    if !item.favorite {
        return StyledText::new(item.title.clone());
    }
    let star = HighlightStyle {
        color: Some(cx.theme().primary),
        ..HighlightStyle::default()
    };
    StyledText::new(format!("★ {}", item.title)).with_highlights([(0.."★".len(), star)])
}

/// A paper with a PDF that was never opened. The sidebar's Unread list also
/// holds papers without a PDF, but those cannot be read, so they get no dot.
fn unread(item: &ItemRow) -> bool {
    item.has_pdf && item.last_page.is_none()
}

/// The accent dot of an unread paper, as in Mail.
fn unread_dot(cx: &App) -> Div {
    div()
        .flex_none()
        .size(UNREAD_DOT)
        .rounded_full()
        .bg(cx.theme().primary)
}

/// The paper's collections after a folder icon, then each tag after a dot in
/// its color, in one muted line that ends with an ellipsis when it is too
/// long. `None` when the paper has neither.
fn labels_line(labels: &Labels, cx: &App) -> Option<Div> {
    if labels.is_empty() {
        return None;
    }
    let muted = cx.theme().muted_foreground;
    let mut text = labels.collections.join(", ");
    let mut dots = Vec::new();
    for (name, color) in &labels.tags {
        if !text.is_empty() {
            text.push_str("   ");
        }
        let start = text.len();
        text.push('●');
        dots.push((
            start..text.len(),
            HighlightStyle {
                color: Some(color.unwrap_or(muted)),
                ..HighlightStyle::default()
            },
        ));
        text.push(' ');
        text.push_str(name);
    }
    Some(
        div()
            .flex()
            .items_center()
            .gap(metrics::TIGHT)
            .min_w_0()
            .text_color(muted)
            .when(!labels.collections.is_empty(), |line| {
                line.child(
                    Icon::new(Lucide::Folder)
                        .size(metrics::ICON_SMALL)
                        .flex_none()
                        .text_color(muted),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(StyledText::new(text).with_highlights(dots)),
            ),
    )
}

/// One line of the list view: the title and its labels, then the authors,
/// the journal, and the year in columns. An unread paper's dot sits in the
/// row's leading padding, so the columns do not move.
pub fn list_row(item: &ItemRow, labels: &Labels, selected: bool, cx: &App) -> Div {
    let theme = cx.theme();
    let identified = item.lookup_status == LookupStatus::Done;
    let muted = theme.muted_foreground;
    let column = |width: Pixels, text: Option<String>| {
        div()
            .flex_none()
            .w(width)
            .truncate()
            .text_small()
            .text_color(muted)
            .child(text.unwrap_or_default())
    };
    let (authors, journal) = if identified {
        // A document has no authors more often than not; its folder
        // tells it apart instead.
        let authors = Some(item.authors.clone()).filter(|authors| !authors.is_empty());
        (authors.or_else(|| folder(item)), venue(item))
    } else {
        (Some(status_line(item, true).to_string()), None)
    };
    // `uniform_list` lays each row out on its own, so only a full width
    // lines the columns up from row to row.
    div()
        .relative()
        .w_full()
        .h(metrics::LIST_ROW_HEIGHT)
        .pl(LIST_DOT_GUTTER)
        .pr(metrics::INSET)
        .flex()
        .items_center()
        .gap(metrics::INSET)
        .rounded(metrics::RADIUS)
        .when(selected, |row| row.bg(theme.list_active))
        .when(!selected, |row| row.hover(|row| row.bg(theme.list_hover)))
        .when(unread(item), |row| {
            row.child(
                unread_dot(cx)
                    .absolute()
                    .left((LIST_DOT_GUTTER - UNREAD_DOT) / 2.)
                    .top((metrics::LIST_ROW_HEIGHT - UNREAD_DOT) / 2.),
            )
        })
        .child(
            Icon::new(match (item.has_pdf, item.kind) {
                (false, _) => Lucide::FileX,
                (true, ItemKind::Document) => Lucide::FilePen,
                (true, _) => Lucide::FileText,
            })
            .size(metrics::ICON_SIZE)
            .text_color(muted),
        )
        .child(
            // The labels give up their width before the title does, so a
            // narrow window still shows the title and the labels get what
            // is left.
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(metrics::INSET)
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .font_family(crate::theme::title_font(cx))
                        .text_body()
                        .text_color(if identified { theme.foreground } else { muted })
                        .child(title(item, cx)),
                )
                .when_some(labels_line(labels, cx), |cell, line| {
                    let mut line = line
                        .max_w(LIST_LABELS_MAX_WIDTH)
                        .overflow_hidden()
                        .text_small();
                    line.style().flex_shrink = Some(LIST_LABELS_SHRINK);
                    cell.child(line)
                }),
        )
        .child(
            column(metrics::LIST_AUTHORS_WIDTH, authors)
                // A folder keeps its end, which names the project.
                .when(identified && item.authors.is_empty(), |cell| {
                    cell.text_ellipsis_start()
                }),
        )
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
        .rounded(metrics::CARD_RADIUS)
        .bg(theme.primary.opacity(0.14))
        .text_color(theme.primary)
        .font_family(crate::theme::title_font(cx))
        .text_size(px(24.))
        .line_height(px(32.))
        .flex()
        .items_center()
        .justify_center()
        .child(letter)
}
