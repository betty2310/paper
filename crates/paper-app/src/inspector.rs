//! The right pane: everything about one paper. The kind, title, authors,
//! venue, and links come first, then the actions, the abstract, the tags,
//! the related works, the tags, the collections, and the details. Each
//! section opens with a hairline and a small uppercase label.

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, Icon, IconName, Selectable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use paper_engine::{CollectionNode, Identifier, ItemDetail, ItemKind, LookupStatus};

use crate::theme::metrics;
use crate::workspace::Workspace;

/// Lines of the abstract shown before "Show More".
const ABSTRACT_LINES: usize = 6;

pub fn inspector(
    detail: &ItemDetail,
    favorite: bool,
    abstract_expanded: bool,
    collections: &[CollectionNode],
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let theme = cx.theme();
    let (foreground, muted, border, link, accent) = (
        theme.foreground,
        theme.muted_foreground,
        theme.border,
        theme.link,
        theme.primary,
    );
    let dark = theme.is_dark();
    let fields = &detail.fields;
    let section = move |label: &'static str| {
        div()
            .flex()
            .flex_col()
            .gap(metrics::GAP)
            .pt(metrics::GAP)
            .border_t_1()
            .border_color(border.opacity(0.6))
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(muted)
                    .child(label.to_uppercase()),
            )
    };
    let link_line = |id: &'static str, text: String, url: String| {
        div()
            .id(id)
            .role(Role::Link)
            .aria_label(text.clone())
            .text_size(px(12.))
            .text_color(link)
            .cursor_pointer()
            .truncate()
            .hover(|line| line.underline())
            .child(text)
            .on_click(move |_, _, cx| cx.open_url(&url))
    };

    let authors = fields
        .creators
        .iter()
        .map(|creator| creator.display_name())
        .filter(|name| !name.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    let venue = [
        fields
            .container_title
            .clone()
            .or_else(|| fields.container_short.clone()),
        fields.year.map(|year| year.to_string()),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    let id = detail.id.clone();
    let pending = detail.lookup_status == LookupStatus::Pending;

    let mut panel =
        div()
            .id("inspector")
            .size_full()
            .overflow_y_scroll()
            .p(metrics::PADDING)
            .flex()
            .flex_col()
            .gap(metrics::PADDING)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(metrics::GAP)
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(muted)
                            .child(kind_label(fields.kind).to_uppercase()),
                    )
                    .child(
                        div()
                            .font_family(crate::theme::title_font(cx))
                            .text_size(px(20.))
                            .line_height(px(26.))
                            .text_color(foreground)
                            .child(fields.title.clone()),
                    )
                    .when(!authors.is_empty(), |header| {
                        header.child(div().text_size(px(13.)).child(authors))
                    })
                    .when(!venue.is_empty(), |header| {
                        header.child(div().text_size(px(12.)).text_color(muted).child(venue))
                    })
                    .when_some(fields.doi.clone(), |header, doi| {
                        header.child(link_line(
                            "doi",
                            doi.clone(),
                            format!("https://doi.org/{doi}"),
                        ))
                    })
                    .when_some(fields.arxiv_id.clone(), |header, arxiv| {
                        header.child(link_line(
                            "arxiv",
                            format!("arXiv:{arxiv}"),
                            format!("https://arxiv.org/abs/{arxiv}"),
                        ))
                    }),
            )
            .when(detail.lookup_status == LookupStatus::Failed, |panel| {
                panel.child(div().text_size(px(12.)).text_color(muted).child(
                    if fields.doi.is_some() || fields.arxiv_id.is_some() {
                        "The metadata lookup failed."
                    } else {
                        "Paper could not identify this PDF. Add its DOI to look it up."
                    },
                ))
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(metrics::GAP)
                    .child({
                        let id = id.clone();
                        Button::new("copy-bibtex")
                            .label("Copy BibTeX")
                            .icon(IconName::Copy)
                            .small()
                            .disabled(pending)
                            .on_click(cx.listener(move |this, _, _, cx| this.copy_bibtex(&id, cx)))
                    })
                    .child({
                        let id = id.clone();
                        Button::new("favorite")
                            .ghost()
                            .small()
                            .icon(Icon::new(IconName::Star).text_color(if favorite {
                                accent
                            } else {
                                muted
                            }))
                            .selected(favorite)
                            .tooltip(if favorite {
                                "Remove from Favorites"
                            } else {
                                "Add to Favorites"
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_favorite(&id, !favorite, cx)
                            }))
                    }),
            );

    if let Some(text) = fields
        .abstract_text
        .as_ref()
        .filter(|text| !text.is_empty())
    {
        panel = panel.child(
            section("Abstract")
                .child(
                    div()
                        .text_size(px(13.))
                        .line_height(px(19.))
                        .when(!abstract_expanded, |text| {
                            text.line_clamp(ABSTRACT_LINES).text_ellipsis()
                        })
                        .child(text.clone()),
                )
                .child(
                    div()
                        .id("abstract-more")
                        .role(Role::Button)
                        .aria_label(if abstract_expanded {
                            "Show Less"
                        } else {
                            "Show More"
                        })
                        .text_size(px(12.))
                        .text_color(link)
                        .cursor_pointer()
                        .child(if abstract_expanded {
                            "Show Less"
                        } else {
                            "Show More"
                        })
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_abstract(cx)))
                        .test_support(),
                ),
        );
    }

    // Works on the same subject, as OpenAlex relates them, to add or open.
    if let Some(doi) = fields.doi.clone().filter(|_| !pending) {
        let works = crate::works::works(cx);
        let preview = works.update(cx, |works, cx| works.preview(&Identifier::Doi(doi), cx));
        if let crate::works::Preview::Ready(work) = preview
            && !work.related.is_empty()
        {
            let related = works.update(cx, |works, cx| works.related(&work, cx));
            panel = panel
                .child(section("Related").child(crate::works::related_list(related, None, cx)));
        }
    }

    panel = panel.child(section("Tags").child(if detail.tags.is_empty() {
        div().text_size(px(12.)).text_color(muted).child("No tags.")
    } else {
        div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .children(detail.tags.iter().map(|tag| {
                let color = tag.color.as_deref().and_then(parse_hex).unwrap_or(muted);
                div()
                    .px(px(8.))
                    .py(px(2.))
                    .rounded_full()
                    .text_size(px(12.))
                    .bg(color.opacity(0.16))
                    .text_color(chip_text(color, dark))
                    .child(tag.name.clone())
            }))
    }));

    let in_collections: Vec<&CollectionNode> = collections
        .iter()
        .filter(|node| detail.collection_ids.contains(&node.id))
        .collect();
    panel = panel.child(section("Collections").child(if in_collections.is_empty() {
        div()
            .text_size(px(12.))
            .text_color(muted)
            .child("Not in a collection.")
    } else {
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .text_size(px(13.))
            .children(in_collections.into_iter().map(|node| node.name.clone()))
    }));

    let rows = [
        ("Publisher", fields.publisher.clone()),
        ("Published", fields.published_date.clone()),
        ("Volume", fields.volume.clone()),
        ("Issue", fields.issue.clone()),
        ("Pages", fields.pages.clone()),
        ("Citation key", detail.citation_key.clone()),
    ];
    panel = panel.child(section("Details").children(rows.into_iter().filter_map(
        |(label, value)| {
            let value = value.filter(|value| !value.is_empty())?;
            Some(
                div()
                    .flex()
                    .gap(metrics::GAP)
                    .text_size(px(12.))
                    .child(
                        div()
                            .w(metrics::DETAIL_LABEL_WIDTH)
                            .flex_none()
                            .text_color(muted)
                            .child(label),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(value)),
            )
        },
    )));
    panel.into_any_element()
}

fn kind_label(kind: Option<ItemKind>) -> &'static str {
    match kind.unwrap_or(ItemKind::Other) {
        ItemKind::JournalArticle => "Journal Article",
        ItemKind::ConferencePaper => "Conference Paper",
        ItemKind::Preprint => "Preprint",
        ItemKind::Other => "Paper",
    }
}

/// A tag color stored as `#RRGGBB`.
pub fn parse_hex(text: &str) -> Option<Hsla> {
    let digits = text.strip_prefix('#')?;
    (digits.len() == 6)
        .then(|| u32::from_str_radix(digits, 16).ok())
        .flatten()
        .map(|value| rgb(value).into())
}

/// A tag's name on its chip: the tag color, moved toward black in Light Mode
/// and toward white in Dark Mode, so even yellow reads.
fn chip_text(color: Hsla, dark: bool) -> Hsla {
    if dark {
        color.blend(white().opacity(0.35))
    } else {
        color.blend(black().opacity(0.45))
    }
}

#[cfg(test)]
mod tests {
    use super::parse_hex;

    #[test]
    fn reads_stored_tag_colors() {
        let red = parse_hex("#D25F55").expect("a color");
        let rgba = red.to_rgb();
        assert!((rgba.r - 0xD2 as f32 / 255.).abs() < 0.01, "{rgba:?}");
        assert!((rgba.b - 0x55 as f32 / 255.).abs() < 0.01, "{rgba:?}");
        assert_eq!(parse_hex("D25F55"), None);
        assert_eq!(parse_hex("#D25F5"), None);
    }
}
