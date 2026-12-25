//! The right pane: everything about one paper. The kind, title, authors,
//! venue, and links come first, then how its lookup stands when it has no
//! details yet, a notice when its PDF is in the library twice, the actions,
//! the PDF (where its file is, or how to get one), the abstract, the
//! related works, the tags, the collections, and the details. Each section
//! opens with a hairline and a small uppercase label.

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::component::{Disableable as _, Icon, IconName, Selectable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use paper_engine::{CollectionNode, Identifier, ItemDetail, ItemKind, LookupStatus};

use std::path::{Path, PathBuf};

use crate::progress::PdfSearch;
use crate::theme::{TypeScale as _, metrics, section_header};
use crate::workspace::Workspace;

/// Lines of the abstract shown before "Show More".
const ABSTRACT_LINES: usize = 6;
/// How far the PDF section's drop highlight reaches past its text.
const DROP_INSET: Pixels = metrics::SNUG;

/// Where the paper's PDF is.
pub struct PdfFiles {
    /// The library's copy, which the reader opens.
    pub copy: PathBuf,
    /// The file the copy was made from, when Paper knows it.
    pub original: Option<PathBuf>,
}

#[allow(clippy::too_many_arguments)]
pub fn inspector(
    detail: &ItemDetail,
    favorite: bool,
    abstract_expanded: bool,
    collections: &[CollectionNode],
    search: Option<&PdfSearch>,
    files: Option<&PdfFiles>,
    copies: usize,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let theme = cx.theme();
    let (foreground, muted, border, link, accent, warning) = (
        theme.foreground,
        theme.muted_foreground,
        theme.border,
        theme.link,
        theme.primary,
        theme.warning,
    );
    let dark = theme.is_dark();
    let fields = &detail.fields;
    let section = |label: &'static str, cx: &App| {
        div()
            .flex()
            .flex_col()
            .gap(metrics::GAP)
            .pt(metrics::GAP)
            .border_t_1()
            .border_color(border.opacity(0.6))
            .child(section_header(label, cx))
    };
    let link_line = |id: &'static str, text: String, url: String| {
        div()
            .id(id)
            .role(Role::Link)
            .aria_label(text.clone())
            .text_small()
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
    let has_identifier = fields.doi.is_some() || fields.arxiv_id.is_some();
    let has_pdf = detail
        .attachments
        .iter()
        .any(|attachment| attachment.mime == "application/pdf");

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
                    .child(section_header(kind_label(fields.kind), cx))
                    .child(
                        div()
                            .font_family(crate::theme::title_font(cx))
                            .text_display()
                            .text_color(foreground)
                            .child(fields.title.clone()),
                    )
                    .when(!authors.is_empty(), |header| {
                        header.child(div().text_prose().child(authors))
                    })
                    .when(!venue.is_empty(), |header| {
                        header.child(div().text_small().text_color(muted).child(venue))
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
            .when(pending, |panel| {
                panel.child(working(
                    ProgressCircle::new("lookup-progress").loading(true),
                    "Looking up details\u{2026}".into(),
                    muted,
                ))
            })
            .when(detail.lookup_status == LookupStatus::Failed, |panel| {
                // A PDF nothing identified has no DOI to look up again.
                let (text, button) = if has_identifier {
                    (
                        "The lookup of this paper\u{2019}s details failed.",
                        "Retry Lookup",
                    )
                } else {
                    (
                        "Paper could not identify this PDF. Add its DOI to look it up, \
                         or keep it as a document.",
                        "Add DOI\u{2026}",
                    )
                };
                let (id, retry_id) = (id.clone(), id.clone());
                panel.child(
                    notice(
                        Icon::new(IconName::TriangleAlert).text_color(warning),
                        text.into(),
                        cx,
                    )
                    .child(
                        div()
                            .flex()
                            .gap(metrics::GAP)
                            .child({
                                let id = id.clone();
                                Button::new("lookup-action")
                                    .label(button)
                                    .icon(if has_identifier {
                                        Lucide::RotateCw
                                    } else {
                                        Lucide::ScanSearch
                                    })
                                    .small()
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if has_identifier {
                                            this.retry_lookup(&id, cx)
                                        } else {
                                            this.ask_doi(&id, window, cx)
                                        }
                                    }))
                            })
                            .when(!has_identifier, |row| {
                                row.child(
                                    Button::new("keep-as-document")
                                        .label("Keep as Document")
                                        .icon(Lucide::FilePen)
                                        .small()
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.keep_as_document(&id, window, cx)
                                        })),
                                )
                                .child(
                                    Button::new("identify-again")
                                        .ghost()
                                        .icon(Lucide::RotateCw)
                                        .small()
                                        .tooltip("Retry Lookup")
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.retry_lookup(&retry_id, cx)
                                        })),
                                )
                            }),
                    ),
                )
            })
            .when(copies > 1, |panel| {
                let id = id.clone();
                panel.child(
                    notice(
                        Icon::new(Lucide::Files).text_color(muted),
                        format!(
                            "This PDF is in the library {copies} times. Merging keeps one \
                             copy with every highlight and note."
                        )
                        .into(),
                        cx,
                    )
                    .child(
                        Button::new("merge-duplicates")
                            .label("Merge Duplicates\u{2026}")
                            .icon(Lucide::Files)
                            .small()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.ask_merge_duplicates(Some(&id), window, cx)
                            })),
                    ),
                )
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

    if let Some(files) = files.filter(|_| has_pdf) {
        panel = panel.child(file_section(section("PDF", cx), files, cx));
    } else if !has_pdf && !pending {
        panel = panel.child(pdf_section(
            section("PDF", cx),
            &id,
            has_identifier,
            search,
            cx,
        ));
    }

    if let Some(text) = fields
        .abstract_text
        .as_ref()
        .filter(|text| !text.is_empty())
    {
        panel = panel.child(
            section("Abstract", cx)
                .child(
                    div()
                        .text_prose()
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
                        .text_small()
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
                .child(section("Related", cx).child(crate::works::related_list(related, None, cx)));
        }
    }

    panel = panel.child(section("Tags", cx).child(if detail.tags.is_empty() {
        div().text_small().text_color(muted).child("No tags.")
    } else {
        div()
            .flex()
            .flex_wrap()
            .gap(metrics::TIGHT)
            .children(detail.tags.iter().map(|tag| {
                let color = tag.color.as_deref().and_then(parse_hex).unwrap_or(muted);
                div()
                    .h(metrics::CHIP_HEIGHT)
                    .px(metrics::GAP)
                    .flex()
                    .items_center()
                    .rounded_full()
                    .text_small()
                    .bg(color.opacity(0.16))
                    .text_color(chip_text(color, dark))
                    .child(tag.name.clone())
            }))
    }));

    let in_collections: Vec<&CollectionNode> = collections
        .iter()
        .filter(|node| detail.collection_ids.contains(&node.id))
        .collect();
    panel = panel.child(
        section("Collections", cx).child(if in_collections.is_empty() {
            div()
                .text_small()
                .text_color(muted)
                .child("Not in a collection.")
        } else {
            div()
                .flex()
                .flex_col()
                .gap(metrics::TIGHT)
                .text_body()
                .children(in_collections.into_iter().map(|node| node.name.clone()))
        }),
    );

    let rows = [
        ("Publisher", fields.publisher.clone()),
        ("Published", fields.published_date.clone()),
        ("Volume", fields.volume.clone()),
        ("Issue", fields.issue.clone()),
        ("Pages", fields.pages.clone()),
        ("Citation key", detail.citation_key.clone()),
    ];
    panel = panel.child(section("Details", cx).children(rows.into_iter().filter_map(
        |(label, value)| {
            let value = value.filter(|value| !value.is_empty())?;
            Some(
                div()
                    .flex()
                    .gap(metrics::GAP)
                    .text_small()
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

/// A quiet card with an icon and a sentence, for something the paper needs.
/// The caller adds its buttons.
fn notice(icon: Icon, text: SharedString, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .p(metrics::INSET)
        .flex()
        .flex_col()
        .items_start()
        .gap(metrics::GAP)
        .rounded(metrics::CARD_RADIUS)
        .bg(theme.background)
        .border_1()
        .border_color(theme.border.opacity(0.6))
        .child(
            div()
                .w_full()
                .flex()
                .gap(metrics::GAP)
                .child(
                    div()
                        .flex_none()
                        .h(metrics::SMALL_LINE)
                        .flex()
                        .items_center()
                        .child(icon.small()),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_small()
                        .text_color(theme.muted_foreground)
                        .child(text),
                ),
        )
}

/// Where the PDF is: the file it was copied from, which the user knows,
/// then the library's own copy, which the reader opens. Each has its name,
/// its folder, and buttons to copy its path and show it in the file manager.
fn file_section(section: Div, files: &PdfFiles, cx: &App) -> Div {
    let mut section = section;
    if let Some(original) = &files.original {
        let present = original.is_file();
        let caption = if present {
            "Original file"
        } else {
            "Original file \u{b7} moved or deleted"
        };
        section = section.child(file_entry("original", caption, original, present, cx));
    }
    section.child(file_entry("copy", "Copy in library", &files.copy, true, cx))
}

fn file_entry(
    key: &'static str,
    caption: &'static str,
    path: &Path,
    present: bool,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let (foreground, muted) = (theme.foreground, theme.muted_foreground);
    let name = path
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let folder = path.parent().map(home_relative).unwrap_or_default();
    let (copied, revealed) = (path.to_path_buf(), path.to_path_buf());
    div()
        .flex()
        .flex_col()
        .gap(metrics::HAIR)
        .child(div().text_small().text_color(muted).child(caption))
        .child(
            div()
                .flex()
                .items_center()
                .gap(metrics::TIGHT)
                // The last button's icon ends where the text does.
                .mr(-metrics::TIGHT)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_body()
                                .text_color(if present { foreground } else { muted })
                                .when(!present, |name| name.line_through())
                                .truncate()
                                .child(name),
                        )
                        .child(
                            // The end of a folder says the most, so a long
                            // one loses its start.
                            div()
                                .text_small()
                                .text_color(muted)
                                .overflow_hidden()
                                .whitespace_nowrap()
                                .text_ellipsis_start()
                                .child(folder),
                        ),
                )
                .child(
                    Button::new(SharedString::from(format!("copy-path-{key}")))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Copy)
                        .tooltip("Copy Path")
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(
                                copied.display().to_string(),
                            ))
                        }),
                )
                .child(
                    Button::new(SharedString::from(format!("reveal-{key}")))
                        .ghost()
                        .xsmall()
                        .icon(Lucide::FolderSearch)
                        .tooltip(crate::item_menu::REVEAL_LABEL)
                        .disabled(!present)
                        .on_click(move |_, _, cx| cx.reveal_path(&revealed)),
                ),
        )
}

/// A folder as the user writes it, with `~` for the home folder on macOS
/// and Linux.
pub fn home_relative(path: &Path) -> String {
    if !cfg!(windows)
        && let Some(home) = directories::UserDirs::new().map(|dirs| dirs.home_dir().to_path_buf())
        && let Ok(rest) = path.strip_prefix(&home)
    {
        return if rest.as_os_str().is_empty() {
            "~".to_string()
        } else {
            format!("~/{}", rest.display())
        };
    }
    path.display().to_string()
}

/// A spinner or a progress ring, then what the work does now.
fn working(ring: ProgressCircle, text: SharedString, muted: Hsla) -> Div {
    div()
        .flex()
        .items_center()
        .gap(metrics::GAP)
        .child(ring.small())
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_small()
                .text_color(muted)
                .child(text),
        )
}

/// A paper without a PDF: where the search for one is, a button to search
/// again, and one to attach a PDF from the computer. A PDF dropped on the
/// section is attached too.
fn pdf_section(
    section: Div,
    id: &str,
    has_identifier: bool,
    search: Option<&PdfSearch>,
    cx: &mut Context<Workspace>,
) -> Div {
    let theme = cx.theme();
    let (muted, drop) = (theme.muted_foreground, theme.primary.opacity(0.08));
    let running = matches!(search, Some(PdfSearch::Running(_)));
    let status = match search {
        Some(PdfSearch::Running(step)) => {
            let (message, detail, share) = PdfSearch::describe(step.as_ref());
            let text = match detail {
                Some(detail) => format!("{message} \u{b7} {detail}"),
                None => format!("{message}\u{2026}"),
            };
            working(
                ProgressCircle::new("pdf-progress")
                    .loading(share.is_none())
                    .value(share.unwrap_or(0.) * 100.),
                text.into(),
                muted,
            )
        }
        Some(PdfSearch::NotFound) => div()
            .text_small()
            .text_color(muted)
            .child("No open access PDF was found."),
        Some(PdfSearch::Failed) => div()
            .text_small()
            .text_color(muted)
            .child("The PDF could not be downloaded."),
        // Open access sources are searched by DOI or arXiv ID.
        None if has_identifier => div()
            .text_small()
            .text_color(muted)
            .child("No PDF yet. Paper can look for an open access copy."),
        None => div()
            .text_small()
            .text_color(muted)
            .child("No PDF yet. Attach one, or drop it here."),
    };
    let find_label = match search {
        Some(PdfSearch::NotFound) => "Search Again",
        Some(PdfSearch::Failed) => "Try Again",
        _ => "Find PDF",
    };
    let (find_id, attach_id, drop_id) = (id.to_string(), id.to_string(), id.to_string());
    // The drop target reaches past the text by its padding, which its
    // margins take back, so the highlight frames the text without moving it.
    section.child(
        div()
            .mx(-DROP_INSET)
            .my(-DROP_INSET)
            .p(DROP_INSET)
            .flex()
            .flex_col()
            .gap(metrics::GAP)
            .rounded(metrics::CARD_RADIUS)
            .drag_over::<ExternalPaths>(move |target, _, _, _| target.bg(drop))
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, window, cx| {
                this.attach_dropped(&drop_id, paths, window, cx)
            }))
            .child(status)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(metrics::GAP)
                .when(has_identifier, |row| {
                    row.child(
                        Button::new("find-pdf")
                            .label(find_label)
                            .icon(Lucide::FileSearch)
                            .small()
                            .disabled(running)
                            .tooltip("Look for an open access PDF in arXiv, OpenAlex, Unpaywall, and Europe PMC")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.find_pdf(&find_id, cx)
                            })),
                    )
                })
                .child(
                    Button::new("attach-pdf")
                        .label("Attach PDF\u{2026}")
                        .icon(Lucide::Paperclip)
                        .small()
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.attach_pdf(&attach_id, window, cx)
                        })),
                ),
            ),
    )
}

fn kind_label(kind: Option<ItemKind>) -> &'static str {
    match kind.unwrap_or(ItemKind::Other) {
        ItemKind::JournalArticle => "Journal Article",
        ItemKind::ConferencePaper => "Conference Paper",
        ItemKind::Preprint => "Preprint",
        ItemKind::Document => "Document",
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
