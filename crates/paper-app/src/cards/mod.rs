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
/// How far each page under the first one sticks out at a top corner of the
/// sheet, the nearer page first: to the right, then to the left.
const PAGE_PEEKS: [f32; 2] = [6., -5.];
/// How far the pages under the first one are pushed up, so that they show
/// along the whole top of the sheet and not below it.
const PAGE_LIFT: f32 = 2.;
/// The line around a sheet. A sheet is white under every theme, so its edge
/// is ink, not the theme's border.
const SHEET_EDGE: f32 = 0.12;
/// A page under the sheet has its shadow in place of a line: ink this far
/// around the page, and this strong, the widest first.
const PAGE_SHADOW: [(f32, f32); 2] = [(2.5, 0.05), (1., 0.09)];
/// From a selected card's sheet to its frame, which clears the pages under
/// the sheet.
const FRAME_OUTSET: Pixels = px(10.);
/// The most lines of a title printed on a sheet.
const TITLE_LINES: usize = 4;
/// The lines of text drawn under a sheet's figure, as shares of its width.
const TEXT_LINES: [f32; 4] = [1., 0.94, 1., 0.62];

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

/// One card: the paper as a sheet of paper, then one line about it.
///
/// The sheet is the paper's first page in small: its title and authors are
/// printed on it, over its first figure and a few lines of text. The star
/// of a favorite and the dot of an unread paper sit on its top corners, its
/// page count near the bottom, and how far it was read along the bottom
/// edge. A sheet is white under every theme, as the figures are, so what is
/// printed on it is ink, not the theme's text color.
///
/// The line under it has the authors, the journal, and the year. A paper
/// without details has what Paper is doing about them there, or a button
/// that asks for them.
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
        .px(metrics::INSET)
        .pt(metrics::PADDING)
        .pb(metrics::INSET)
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
            offset: point(px(0.), px(8.)),
            blur_radius: px(22.),
            spread_radius: px(-6.),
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
        )
        .when(!item.authors.is_empty(), |sheet| {
            sheet.child(
                div()
                    .w_full()
                    .flex_none()
                    .mt(metrics::HAIR)
                    .text_label()
                    .font_weight(FontWeight::NORMAL)
                    .text_center()
                    .text_color(ink.opacity(0.5))
                    .truncate()
                    .child(item.authors.clone()),
            )
        });
    // The figure takes the room the title leaves.
    let figure = div()
        .w_full()
        .flex_1()
        .min_h_0()
        .my(metrics::GAP)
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
        // The pages under the first one: one for a second page, two for
        // a longer paper.
        .when_some(
            pages.map(|pages| (pages as usize).saturating_sub(1).min(PAGE_PEEKS.len())),
            |stack, under| stack.child(pages_under(under)),
        )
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
                    .top(-metrics::CHIP_HEIGHT / 2.)
                    .right(-metrics::CHIP_HEIGHT / 2.)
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
                            .text_color(accent),
                    ),
            )
        });
    let caption = div()
        .w_full()
        .h(metrics::CHIP_HEIGHT)
        .flex()
        .items_center()
        .justify_center()
        .text_small()
        .text_color(muted);
    let caption = match (item.lookup_status, folder_line(item, cx)) {
        (LookupStatus::Failed, _) => caption.child(identify_button(index, item, cx)),
        (_, Some(folder)) => caption.child(folder),
        _ => caption.child(div().min_w_0().truncate().child(meta_line(item))),
    };
    div()
        .relative()
        .w(px(width))
        .flex_none()
        .flex()
        .flex_col()
        .gap(metrics::GAP)
        // The frame of the selected card, around its sheet and its line.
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

/// The pages under a card's sheet, as loose sheets lie: each is turned a
/// little about a bottom corner of the sheet, so it shows above the sheet
/// and at one side of it, and none shows below. GPUI turns no element, so
/// the pages are painted as paths, the lowest first.
fn pages_under(count: usize) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |sheet, _, window, _| {
            let reach = sheet.dilate(FRAME_OUTSET);
            if !window.content_mask().bounds.intersects(&reach) {
                return;
            }
            let ink = gpui_kit::black();
            for peek in PAGE_PEEKS[..count].iter().rev() {
                let shadow = PAGE_SHADOW.map(|(grow, strength)| (grow, ink.opacity(strength)));
                for (grow, color) in shadow.into_iter().chain([(0., gpui_kit::white())]) {
                    if let Some(page) = turned_page(sheet, *peek, grow) {
                        window.paint_path(page, color);
                    }
                }
            }
        },
    )
    .absolute()
    .size_full()
}

/// The sheet's outline, `grow` larger on each side, turned until its top
/// corner is `peek` to the right of the sheet's: clockwise about the bottom
/// right corner, or the other way about the bottom left one when `peek` is
/// negative. It is then lifted by `PAGE_LIFT`.
fn turned_page(sheet: Bounds<Pixels>, peek: f32, grow: f32) -> Option<Path> {
    let (left, top) = (f32::from(sheet.left()), f32::from(sheet.top()));
    let (right, bottom) = (f32::from(sheet.right()), f32::from(sheet.bottom()));
    let pivot = (if peek > 0. { right } else { left }, bottom);
    let (sin, cos) = (peek / (bottom - top)).sin_cos();
    let turn = |(x, y): (f32, f32)| {
        let (x, y) = (x - pivot.0, y - pivot.1);
        point(
            px(pivot.0 + x * cos - y * sin),
            px(pivot.1 + x * sin + y * cos - PAGE_LIFT),
        )
    };
    let (left, top, right, bottom) = (left - grow, top - grow, right + grow, bottom + grow);
    let radius = f32::from(SHEET_RADIUS) + grow;
    // Each corner, with where its curve starts and ends, clockwise.
    let corners = [
        ((left, top), (left, top + radius), (left + radius, top)),
        ((right, top), (right - radius, top), (right, top + radius)),
        (
            (right, bottom),
            (right, bottom - radius),
            (right - radius, bottom),
        ),
        (
            (left, bottom),
            (left + radius, bottom),
            (left, bottom - radius),
        ),
    ];
    let mut path = PathBuilder::fill();
    path.move_to(turn(corners[0].1));
    for (corner, from, to) in corners {
        path.line_to(turn(from));
        path.curve_to(turn(to), turn(corner));
    }
    path.close();
    path.build().ok()
}

/// A sheet is a Letter page: 8.5 by 11.
fn sheet_height(width: f32) -> f32 {
    (width * 11. / 8.5).round()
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
                        // A paper without details is as easy to read as
                        // any other; its authors column says what it needs.
                        .text_color(theme.foreground)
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
