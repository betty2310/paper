//! The papers of the library tab: cards in a grid of sheets (`layout`),
//! and one line per paper for the list.

pub mod layout;

use std::sync::Arc;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use paper_engine::{ItemKind, ItemRow, LookupStatus};

use crate::theme::{TypeScale as _, metrics};
use crate::workspace::Workspace;

/// The widest the labels after a title in the list view grow, so a paper
/// with many tags leaves the title room.
const LIST_LABELS_MAX_WIDTH: Pixels = px(240.);
/// How much faster than the title the labels shrink in the list view.
const LIST_LABELS_SHRINK: f32 = 100.;
/// The list row's leading padding, which holds the unread dot.
const LIST_DOT_GUTTER: Pixels = px(16.);
const UNREAD_DOT: Pixels = px(6.);
/// The same dot on the corner of a card's sheet, where it is seen from
/// across the grid.
const CARD_DOT: Pixels = px(10.);
/// The corners of a sheet of paper, sharper than a card's.
const SHEET_RADIUS: Pixels = px(3.);
/// A paper has one page under its sheet for each this many pages, so a
/// long paper is a thick pile.
const PAGES_PER_SHEET: usize = 5;
/// The most pages under a sheet. The pile stays inside the selected card's
/// frame.
const PILE_MAX: usize = 3;
/// How far a page under the sheet sticks out to the right of the top right
/// corner of the one above it.
const PAGE_PEEK: f32 = 5.;
/// How far a page's left edge is in from that of the one above it, so the
/// pile steps to the right at its top left corner.
const PAGE_INSET: f32 = 4.;
/// How far a page is pushed up from the one above it, so that it shows
/// along the whole top of the sheet and not below it.
const PAGE_LIFT: f32 = 1.5;
/// The line around a sheet. A sheet is white under every theme, so its edge
/// is ink, not the theme's border.
const SHEET_EDGE: f32 = 0.12;
/// How much darker than the one above it a page under the sheet is. The
/// pages have no shadows: a page further down is a flat shade further back.
const PAGE_SHADE: f32 = 0.01;
/// The sides of the polygon that stands for a quarter circle at a page's
/// corner. They are within a twentieth of a pixel of the curve.
const ARC_STEPS: usize = 4;
/// From a selected card's sheet to its frame, which clears the pages under
/// the sheet.
const FRAME_OUTSET: Pixels = px(20.);
/// The most lines of a title printed on a sheet.
const TITLE_LINES: usize = 5;
/// The lines of text drawn under a sheet's figure, as shares of its width.
const TEXT_LINES: [f32; 3] = [1., 0.94, 0.62];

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

/// One card: the paper as a sheet of paper, then two lines about it.
///
/// The sheet is the paper's first page in small: its title is printed
/// over its first figure and a few lines of text. The star
/// of a favorite and the dot of an unread paper sit on its top corners, its
/// page count near the bottom, and how far it was read along the bottom
/// edge. A sheet is white under every theme, as the figures are, so what is
/// printed on it is ink, not the theme's text color.
///
/// Under it are the authors, then the journal and the year on a line of
/// their own. A document has its folder on the second line. A paper without
/// details has what Paper is doing about them there, or a button that asks
/// for them. Every card keeps the room of both lines, so the rows of the
/// grid are level.
pub fn card(
    index: usize,
    item: &ItemRow,
    picture: Option<Arc<RenderImage>>,
    width: f32,
    selected: bool,
    cx: &mut Context<Workspace>,
) -> Div {
    let theme = cx.theme();
    let (accent, border, muted) = (theme.primary, theme.border, theme.muted_foreground);
    let ink = gpui_kit::black();
    let edge = ink.opacity(SHEET_EDGE);
    let mut sheet = div()
        .absolute()
        .size_full()
        .px(metrics::GAP)
        .py(metrics::INSET)
        .flex()
        .flex_col()
        .items_center()
        .rounded(SHEET_RADIUS)
        .bg(gpui_kit::white())
        .border_1()
        .border_color(edge)
        // The sheet lies over the desk: one wide, soft shadow below it. Its
        // edge is the line around it, so it needs no second shadow there.
        .shadow(vec![BoxShadow {
            color: ink.opacity(0.22),
            offset: point(px(0.), metrics::SNUG),
            blur_radius: metrics::PADDING,
            spread_radius: -metrics::TIGHT,
            inset: false,
        }])
        .overflow_hidden()
        .child(
            div()
                .w_full()
                .flex_none()
                .font_family(crate::theme::title_font(cx))
                .font_weight(FontWeight::SEMIBOLD)
                .text_small()
                .text_center()
                .text_color(ink.opacity(0.88))
                .line_clamp(TITLE_LINES)
                .text_ellipsis()
                .child(item.title.clone()),
        );
    // The figure takes the room the title leaves.
    let figure = div()
        .w_full()
        .flex_1()
        .min_h_0()
        .my(metrics::SNUG)
        .flex()
        .items_center()
        .justify_center();
    sheet = if item.has_pdf {
        sheet
            .child(figure.when_some(picture, |figure, picture| {
                figure.child(img(picture).size_full().object_fit(ObjectFit::Contain))
            }))
            .child(
                div()
                    .w_full()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(metrics::TIGHT)
                    .children(TEXT_LINES.map(|share| {
                        div()
                            .h(metrics::HAIR)
                            .w(relative(share))
                            .rounded_full()
                            .bg(ink.opacity(0.1))
                    })),
            )
    } else {
        // A PDF dropped on a paper without one is attached to it.
        let tint = accent.opacity(0.12);
        sheet
            .child(
                figure
                    .flex_col()
                    .gap(metrics::TIGHT)
                    .text_label()
                    .text_color(ink.opacity(0.4))
                    .child(
                        Icon::new(Lucide::FileX)
                            .size(metrics::ICON_SIZE)
                            .text_color(ink.opacity(0.4)),
                    )
                    .child("No PDF"),
            )
            .drag_over::<ExternalPaths>(move |sheet, _, _, _| sheet.bg(tint).border_color(accent))
    };
    if let Some(share) = read_share(item) {
        sheet = sheet.child(
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .h(metrics::MARK_WIDTH)
                .bg(ink.opacity(0.08))
                .child(div().h_full().w(relative(share)).bg(accent)),
        );
    }
    let pages = item.page_count.filter(|pages| *pages > 0);
    let stack = div()
        .relative()
        .w_full()
        .h(px(sheet_height(width)))
        .when_some(pages.map(|pages| pile(pages as usize)), |stack, under| {
            stack.child(pages_under(under))
        })
        .child(sheet)
        .when_some(pages, |stack, pages| {
            stack.child(
                div()
                    .absolute()
                    .right(-metrics::TIGHT)
                    .bottom(metrics::INSET - metrics::HAIR)
                    .h(metrics::SMALL_LINE)
                    .px(metrics::SNUG)
                    .rounded_full()
                    .bg(ink.opacity(0.8))
                    .text_label()
                    .text_color(gpui_kit::white())
                    .child(format!("{pages} pp")),
            )
        })
        .when(unread(item), |stack| {
            stack.child(
                unread_dot(cx)
                    .size(CARD_DOT)
                    .absolute()
                    .top(-CARD_DOT / 2.)
                    .left(-CARD_DOT / 2.),
            )
        })
        .when(item.favorite, |stack| {
            stack.child(
                div()
                    .absolute()
                    // On the sheet's corner, clear of the selected card's frame.
                    .top(-metrics::GAP)
                    .right(-metrics::GAP)
                    .size(metrics::CHIP_HEIGHT)
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(crate::theme::raised(cx))
                    .border_1()
                    .border_color(border)
                    .shadow_xs()
                    .child(
                        Icon::new(IconName::StarFill)
                            .size(metrics::ICON_SMALL)
                            .text_color(crate::theme::star()),
                    ),
            )
        });
    let caption = div()
        .w_full()
        .h(metrics::SMALL_LINE * 2.)
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .text_small()
        .text_color(muted);
    let line = |text: String| div().max_w_full().truncate().child(text);
    let caption = if item.lookup_status == LookupStatus::Failed {
        caption.child(identify_button(index, item, cx))
    } else {
        let (first, second) = caption_lines(item);
        let caption = caption.justify_start();
        match folder_line(item, cx) {
            // A document's folder tells it from another draft, which
            // "Document" does not: only its authors come before it.
            Some(folder) => caption
                .children(first.filter(|_| !item.authors.is_empty()).map(line))
                .child(folder.max_w_full()),
            None => caption.children(first.map(line)).children(second.map(line)),
        }
    };
    div()
        .relative()
        .w(px(width))
        .flex_none()
        .flex()
        .flex_col()
        .gap(metrics::SNUG)
        // The frame of the selected card, around its sheet and caption.
        .when(selected, |card| {
            card.child(
                div()
                    .absolute()
                    .top(-FRAME_OUTSET)
                    .left(-FRAME_OUTSET)
                    .right(-FRAME_OUTSET)
                    .bottom(-metrics::TIGHT)
                    .rounded(metrics::CARD_RADIUS)
                    .border_2()
                    .border_color(accent)
                    .bg(accent.opacity(0.06)),
            )
        })
        .child(stack)
        .child(caption)
}

/// How many pages lie under the sheet of a paper of `pages` pages: none
/// for a single page, then one for each `PAGES_PER_SHEET` pages or part of
/// them, up to `PILE_MAX`.
fn pile(pages: usize) -> usize {
    if pages < 2 {
        return 0;
    }
    pages.div_ceil(PAGES_PER_SHEET).min(PILE_MAX)
}

/// The pages under a card's sheet, as a pile that was not squared up lies:
/// each is turned a little further clockwise about the sheet's bottom right
/// corner and starts a little further right, so the pile steps up and to
/// the right at the sheet's top left corner, fans out at its right, and
/// shows nothing at its left or below it. A page is flat, with the sheet's
/// hairline edge and no shadow. GPUI turns no element, so the pages are
/// painted as paths, the lowest first.
fn pages_under(count: usize) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |sheet, _, window, _| {
            if !window
                .content_mask()
                .bounds
                .intersects(&sheet.dilate(FRAME_OUTSET))
            {
                return;
            }
            let edge = hsla(0., 0., 1. - SHEET_EDGE, 1.);
            for depth in (1..=count).rev() {
                let depth = depth as f32;
                let paper = hsla(0., 0., 1. - PAGE_SHADE * depth, 1.);
                for (grow, color) in [(0., edge), (-1., paper)] {
                    let mut path = PathBuilder::fill();
                    path.add_polygon(&turned_page(sheet, depth, grow), true);
                    if let Ok(path) = path.build() {
                        window.paint_path(path, color);
                    }
                }
            }
        },
    )
    .absolute()
    .size_full()
}

/// The outline of the page `depth` pages under the sheet, `grow` larger on
/// each side: the sheet's, with its left edge `PAGE_INSET` further in for
/// each page, turned clockwise about the sheet's bottom right corner until
/// its top right corner is `PAGE_PEEK` further right for each page, and
/// then lifted by `PAGE_LIFT` for each. The outline is a polygon, clockwise,
/// with `ARC_STEPS` sides around each corner.
fn turned_page(sheet: Bounds<Pixels>, depth: f32, grow: f32) -> Vec<Point<Pixels>> {
    let (left, top) = (f32::from(sheet.left()), f32::from(sheet.top()));
    let (right, bottom) = (f32::from(sheet.right()), f32::from(sheet.bottom()));
    let pivot = (right, bottom);
    let (sin, cos) = (depth * PAGE_PEEK / (bottom - top)).sin_cos();
    let radius = (f32::from(SHEET_RADIUS) + grow).max(0.);
    let (left, top, right, bottom) = (
        left + depth * PAGE_INSET - grow + radius,
        top - grow + radius,
        right + grow - radius,
        bottom + grow - radius,
    );
    // Only the top and right edges show. Close the path just inside the
    // front sheet rather than painting the entire page behind it.
    let turn = |(x, y): (f32, f32)| {
        let (x, y) = (x - pivot.0, y - pivot.1);
        point(
            px(pivot.0 + x * cos - y * sin),
            px(pivot.1 + x * sin + y * cos - depth * PAGE_LIFT),
        )
    };
    [(left, top), (right, top), (right, bottom)]
        .into_iter()
        .enumerate()
        .flat_map(|(corner, center)| {
            (0..=ARC_STEPS).map(move |step| {
                let quarter = corner as f32 + 2. + step as f32 / ARC_STEPS as f32;
                let (y, x) = (quarter * std::f32::consts::FRAC_PI_2).sin_cos();
                (center.0 + radius * x, center.1 + radius * y)
            })
        })
        .map(turn)
        .chain([
            point(sheet.right() - SHEET_RADIUS, sheet.top() + SHEET_RADIUS),
            turn((left - radius, top + f32::from(FRAME_OUTSET))),
        ])
        .collect()
}

/// Keep room for a five-line title and a figure even in a narrow pane.
fn sheet_height(width: f32) -> f32 {
    (width * 5. / 4.).round().max(metrics::SHEET_MIN_WIDTH)
}

/// Where the sheet is in a card `width` wide.
pub fn sheet_bounds(width: f32) -> Bounds<Pixels> {
    let size = size(px(width), px(sheet_height(width)));
    Bounds::new(Point::default(), size)
}

/// Where the file icon is in a row of the list.
pub fn list_icon_bounds() -> Bounds<Pixels> {
    let top = (metrics::LIST_ROW_HEIGHT - metrics::ICON_SIZE) / 2.;
    let size = size(metrics::ICON_SIZE, metrics::ICON_SIZE);
    Bounds::new(point(LIST_DOT_GUTTER, top), size)
}

/// The button under the sheet of a paper whose lookup failed. A PDF nothing
/// identified asks for its DOI; a DOI no source answered for is looked up
/// again.
fn identify_button(
    index: usize,
    item: &ItemRow,
    cx: &mut Context<Workspace>,
) -> impl IntoElement + use<> {
    let warning = cx.theme().warning;
    let (id, has_doi) = (item.id.clone(), item.doi.is_some());
    let label = if has_doi { "Retry Lookup" } else { "Identify" };
    div()
        .id(("identify", index))
        .role(Role::Button)
        .aria_label(label)
        .h(metrics::CHIP_HEIGHT)
        .px(metrics::GAP)
        .flex()
        .items_center()
        .gap(metrics::TIGHT)
        .rounded(metrics::RADIUS)
        .bg(warning.opacity(0.14))
        .hover(|button| button.bg(warning.opacity(0.24)))
        .text_color(warning)
        .child(
            Icon::new(IconName::TriangleAlert)
                .size(metrics::ICON_SMALL)
                .text_color(warning),
        )
        .child(label)
        .on_click(cx.listener(move |this, _, window, cx| {
            if has_doi {
                this.retry_lookup(&id, cx)
            } else {
                this.ask_doi(&id, window, cx)
            }
        }))
        .test_support()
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

/// The document's folder after a disk icon, in the middle of the card's
/// line, losing its start when long, since its end names the project.
fn folder_line(item: &ItemRow, cx: &App) -> Option<Div> {
    let folder = folder(item)?;
    let muted = cx.theme().muted_foreground;
    Some(
        div()
            .flex()
            .items_center()
            .gap(metrics::TIGHT)
            .min_w_0()
            .child(
                Icon::new(Lucide::HardDrive)
                    .size(metrics::ICON_SMALL)
                    .flex_none()
                    .text_color(muted),
            )
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis_start()
                    .child(folder),
            ),
    )
}

/// The two lines under a card's sheet: the authors, then the journal and
/// the year. A paper without authors starts with its journal, and one whose
/// details are still looked up says so.
fn caption_lines(item: &ItemRow) -> (Option<String>, Option<String>) {
    if item.lookup_status != LookupStatus::Done {
        return (Some(status_line(item, false).to_string()), None);
    }
    let source = [venue(item), item.year.map(|year| year.to_string())]
        .into_iter()
        .flatten()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" \u{b7} ");
    let source = Some(source).filter(|source| !source.is_empty());
    match Some(item.authors.clone()).filter(|authors| !authors.is_empty()) {
        Some(authors) => (Some(authors), source),
        None => (source, None),
    }
}

/// The line under a title in the palette: the authors, the journal, and the year, or what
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

/// The title, after a gold star when the paper is a favorite.
fn title(item: &ItemRow) -> StyledText {
    if !item.favorite {
        return StyledText::new(item.title.clone());
    }
    let star = HighlightStyle {
        color: Some(crate::theme::star()),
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
                        // A paper without details is as easy to read as
                        // any other; its authors column says what it needs.
                        .text_color(theme.foreground)
                        .child(title(item)),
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
                })
                .when(item.lookup_status == LookupStatus::Failed, |cell| {
                    cell.text_color(theme.warning)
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

/// How far the paper was read, from 0 to 1, once it was opened: the page
/// the reader is on of its pages, as on the paper's tab.
fn read_share(item: &ItemRow) -> Option<f32> {
    let (page, count) = (item.last_page?, item.page_count?);
    (count > 0).then(|| ((page + 1) as f32 / count as f32).clamp(0., 1.))
}

#[cfg(test)]
mod tests {
    use super::pile;

    #[test]
    fn a_pile_has_a_page_for_each_five_pages_of_the_paper() {
        // A single page has nothing under it, and a long paper stops at three.
        for (pages, under) in [
            (0, 0),
            (1, 0),
            (2, 1),
            (5, 1),
            (6, 2),
            (10, 2),
            (11, 3),
            (400, 3),
        ] {
            assert_eq!(pile(pages), under, "{pages}");
        }
    }
}
