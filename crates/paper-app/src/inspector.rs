//! The library inspector and reader Details view. The kind, title, authors,
//! venue, and links come first, then the actions: one main button that
//! opens the PDF where reading stopped, the Cite menu, and the star. Under
//! them are what the paper needs (how its lookup stands, a notice when its
//! PDF is in the library twice, how to get a PDF), then what the user
//! reads: the abstract, the notes and highlights, and the related works.
//! The tags and collections, the details, and where the file is come last.
//! Each section opens with a small label.

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::component::{Disableable as _, Icon, IconName, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use paper_engine::{
    Annotation, AnnotationKind, CollectionNode, Identifier, ItemDetail, ItemKind, LookupStatus, Tag,
};

use std::path::{Path, PathBuf};

use crate::progress::PdfSearch;
use crate::theme::{TypeScale as _, metrics, section_header};
use crate::workspace::Workspace;

/// Lines of the abstract shown before "Show More".
const ABSTRACT_LINES: usize = 6;
/// How far the PDF section's drop highlight reaches past its text.
const DROP_INSET: Pixels = metrics::SNUG;
/// The notes and highlights listed before the line that counts the rest.
const MARKS_SHOWN: usize = 5;
/// Lines of one note or highlight.
const MARK_LINES: usize = 3;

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
    library_marks: Option<&[Annotation]>,
    favorite: bool,
    abstract_expanded: bool,
    collections: &[CollectionNode],
    tags: &[Tag],
    search: Option<&PdfSearch>,
    files: Option<&PdfFiles>,
    copies: usize,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let theme = cx.theme();
    let (foreground, muted, link, warning) = (
        theme.foreground,
        theme.muted_foreground,
        theme.link,
        theme.warning,
    );
    let (quiet, chip_surface) = (
        theme.foreground.opacity(0.07),
        crate::theme::chip_surface(cx),
    );
    let workspace = cx.entity().downgrade();
    let fields = &detail.fields;
    let section = |label: SharedString, cx: &App| {
        div()
            .flex()
            .flex_col()
            .gap(metrics::GAP)
            .child(section_header(label, cx))
    };
    let link_line = |id: &'static str, text: String, url: String| {
        div()
            .id(id)
            .role(Role::Link)
            .aria_label(text.clone())
            .max_w_full()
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
    .join(" \u{b7} ");
    let id = detail.id.clone();
    let pending = detail.lookup_status == LookupStatus::Pending;
    let has_identifier = fields.doi.is_some() || fields.arxiv_id.is_some();
    let pdf = detail
        .attachments
        .iter()
        .find(|attachment| attachment.mime == "application/pdf");
    let has_pdf = pdf.is_some();
    let pages = pdf
        .and_then(|pdf| pdf.page_count)
        .filter(|pages| *pages > 0);
    // The venue, the year, and the links run on as one line that wraps
    // between them.
    let (doi, arxiv) = (fields.doi.clone(), fields.arxiv_id.clone());
    let mut source = Vec::new();
    if !venue.is_empty() {
        // The dot is in the text, so it stays after the last word of a venue
        // that takes two lines.
        let dot = if doi.is_some() || arxiv.is_some() {
            " \u{b7}"
        } else {
            ""
        };
        source.push(
            div()
                .max_w_full()
                .child(format!("{venue}{dot}"))
                .into_any_element(),
        );
    }
    if let Some(doi) = doi {
        let url = format!("https://doi.org/{doi}");
        source.push(
            div()
                .max_w_full()
                .flex()
                .gap(metrics::TIGHT)
                .child(link_line("doi", doi, url))
                .when(arxiv.is_some(), |link| link.child("\u{b7}"))
                .into_any_element(),
        );
    }
    if let Some(arxiv) = arxiv {
        let url = format!("https://arxiv.org/abs/{arxiv}");
        let link = link_line("arxiv", format!("arXiv:{arxiv}"), url);
        source.push(div().max_w_full().child(link).into_any_element());
    }
    let has_source = !source.is_empty();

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
                    .gap(metrics::TIGHT)
                    .child(section_header(kind_label(fields.kind), cx))
                    .child(
                        div()
                            .font_family(crate::theme::title_font(cx))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_heading()
                            .text_color(foreground)
                            .child(fields.title.clone()),
                    )
                    .when(!authors.is_empty(), |header| {
                        header.child(div().text_prose().text_color(muted).child(authors))
                    })
                    .when(has_source, |header| {
                        header.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_x(metrics::TIGHT)
                                .text_prose()
                                .text_color(muted)
                                .children(source),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(metrics::GAP)
                    .when_some(pdf.filter(|_| library_marks.is_some()), |row, pdf| {
                        // The main button: back to where reading stopped.
                        let label = match (pdf.last_page, pages) {
                            (Some(page), Some(pages)) => {
                                format!(
                                    "Continue \u{b7} p. {} of {pages}",
                                    (page.max(0) + 1).min(pages)
                                )
                            }
                            (Some(page), None) => format!("Continue \u{b7} p. {}", page.max(0) + 1),
                            (None, _) => "Read".to_string(),
                        };
                        let id = id.clone();
                        row.child(
                            Button::new("read").primary().label(label).on_click(
                                cx.listener(move |this, _, _, cx| this.show_item(&id, cx)),
                            ),
                        )
                    })
                    .child({
                        let (workspace, id) = (workspace.clone(), id.clone());
                        Button::new("cite")
                            .outline()
                            .label("Cite")
                            .dropdown_caret(true)
                            // A paper still being looked up has no metadata to
                            // cite yet.
                            .disabled(pending)
                            .dropdown_menu(move |menu, _, _| {
                                let (citation, bibtex) = (id.clone(), id.clone());
                                menu.item(
                                    PopupMenuItem::new("Copy Citation")
                                        .icon(crate::icons::menu(Lucide::Quote))
                                        .on_click(crate::item_menu::run(
                                            &workspace,
                                            move |this, _, cx| this.copy_citation(&citation, cx),
                                        )),
                                )
                                .item(
                                    PopupMenuItem::new("Copy BibTeX")
                                        .icon(crate::icons::menu(IconName::Copy))
                                        .on_click(crate::item_menu::run(
                                            &workspace,
                                            move |this, _, cx| this.copy_bibtex(&bibtex, cx),
                                        )),
                                )
                            })
                    })
                    .child({
                        let id = id.clone();
                        Button::new("favorite")
                            .outline()
                            .icon(if favorite {
                                Icon::new(IconName::StarFill).text_color(crate::theme::star())
                            } else {
                                Icon::new(IconName::Star).text_color(muted)
                            })
                            .tooltip(if favorite {
                                "Remove from Favorites"
                            } else {
                                "Add to Favorites"
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.set_favorite(&id, !favorite, cx)
                            }))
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
                            .flex_wrap()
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
            });

    if !has_pdf && !pending {
        panel = panel.child(pdf_section(
            section("PDF".into(), cx),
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
            section("Abstract".into(), cx)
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

    // What the user wrote on the PDF, in reading order. A row opens the PDF
    // at its page.
    let marks: Vec<(&Annotation, String, Option<String>)> = library_marks
        .unwrap_or_default()
        .iter()
        .filter_map(|mark| {
            let (text, comment) = mark_text(mark)?;
            Some((mark, text, comment))
        })
        .collect();
    if !marks.is_empty() {
        let hover = cx.theme().list_hover;
        let shown = marks.iter().take(MARKS_SHOWN).enumerate();
        let rows = shown.map(|(index, (mark, text, comment))| {
            let (id, page) = (id.clone(), mark.page_index.max(0) as usize);
            let kind = match mark.kind {
                AnnotationKind::Highlight => "highlight",
                AnnotationKind::Note => "note",
                AnnotationKind::Text => "text box",
            };
            div()
                .id(("mark", index))
                .role(Role::Link)
                .flex()
                .gap(metrics::GAP)
                .py(metrics::HAIR)
                .pr(metrics::GAP)
                .rounded_r(metrics::RADIUS)
                .cursor_pointer()
                .hover(|row| row.bg(hover))
                .child(
                    div()
                        .flex_none()
                        .w(metrics::MARK_WIDTH)
                        .rounded_full()
                        .bg(crate::markup::color(&mark.color)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .text_prose()
                                .line_clamp(MARK_LINES)
                                .text_ellipsis()
                                .child(text.clone()),
                        )
                        .when_some(comment.clone(), |lines, comment| {
                            lines.child(
                                div()
                                    .text_small()
                                    .line_clamp(MARK_LINES)
                                    .text_ellipsis()
                                    .child(comment),
                            )
                        })
                        .child(
                            div()
                                .text_small()
                                .text_color(muted)
                                .child(format!("p. {} \u{b7} {kind}", page + 1)),
                        ),
                )
                .on_click(cx.listener(move |this, _, _, cx| this.show_item_at(&id, page, cx)))
                .test_support()
        });
        let rest = marks.len().saturating_sub(MARKS_SHOWN);
        panel = panel.child(
            section(
                format!("Notes & highlights \u{b7} {}", marks.len()).into(),
                cx,
            )
            .child(div().flex().flex_col().gap(metrics::SNUG).children(rows))
            .when(rest > 0, |section| {
                section.child(
                    div()
                        .text_small()
                        .text_color(muted)
                        .child(format!("{rest} more in the PDF")),
                )
            }),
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
            panel = panel.child(
                section("Related".into(), cx).child(crate::works::related_list(related, None, cx)),
            );
        }
    }

    // The chips of the paper's collections and tags, then the chip that
    // opens the menu to change them.
    let label_chip = || {
        div()
            .h(metrics::CHIP_HEIGHT)
            .max_w_full()
            .px(metrics::GAP)
            .flex()
            .items_center()
            .gap(metrics::TIGHT)
            .rounded_full()
            .text_small()
    };
    let in_collections = collections
        .iter()
        .filter(|node| detail.collection_ids.contains(&node.id))
        .map(|node| {
            label_chip()
                .bg(quiet)
                .child(
                    Icon::new(Lucide::Folder)
                        .size(metrics::ICON_SMALL)
                        .text_color(muted),
                )
                .child(div().min_w_0().truncate().child(node.name.clone()))
        });
    // A tag shows in the theme's own color of its name, as in the sidebar.
    let tagged: Vec<Div> = detail
        .tags
        .iter()
        .map(|tag| {
            let color = crate::theme::tag_color(tag.color.as_deref(), cx).unwrap_or(muted);
            let chip = chip_surface.blend(color.opacity(crate::theme::CHIP_TINT));
            label_chip()
                // The gap less the border.
                .px(metrics::GAP - px(1.))
                .border_1()
                .border_color(crate::theme::chip_border(color, cx))
                .bg(chip)
                .text_color(crate::theme::chip_text(color, chip, cx))
                .child(div().min_w_0().truncate().child(tag.name.clone()))
        })
        .collect();
    let menu = crate::item_menu::Labels {
        id: id.clone().into(),
        collections: collections
            .iter()
            .map(|node| (node.clone(), detail.collection_ids.contains(&node.id)))
            .collect(),
        tags: tags
            .iter()
            .map(|tag| (tag.clone(), detail.tags.iter().any(|own| own.id == tag.id)))
            .collect(),
    };
    panel = panel.child(
        section("Tags & collections".into(), cx).child(
            div()
                .flex()
                .flex_wrap()
                .gap(metrics::TIGHT)
                .children(in_collections)
                .children(tagged)
                .child(
                    Button::new("add-label")
                        .outline()
                        .xsmall()
                        .icon(IconName::Plus)
                        .label("Add")
                        .h(metrics::CHIP_HEIGHT)
                        .rounded_full()
                        .border_dashed()
                        .text_color(muted)
                        .tooltip("Add to a Collection or Tag")
                        .dropdown_menu(move |popup, _, _| menu.build(popup, &workspace)),
                ),
        ),
    );

    let rows = [
        ("Publisher", fields.publisher.clone()),
        ("Published", fields.published_date.clone()),
        ("Volume", fields.volume.clone()),
        ("Issue", fields.issue.clone()),
        ("Pages", fields.pages.clone()),
        ("Citation key", detail.citation_key.clone()),
    ];
    let rows: Vec<Div> = rows
        .into_iter()
        .filter_map(|(label, value)| {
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
        })
        .collect();
    if !rows.is_empty() {
        panel = panel.child(section("Details".into(), cx).children(rows));
    }

    if let Some(files) = files.filter(|_| has_pdf) {
        let length = match pages {
            Some(1) => "PDF \u{b7} 1 page".to_string(),
            Some(pages) => format!("PDF \u{b7} {pages} pages"),
            None => "PDF".to_string(),
        };
        panel = panel.child(file_section(
            section("File".into(), cx).child(div().text_small().child(length)),
            files,
            cx,
        ));
    }
    panel.into_any_element()
}

/// What a note or highlight says: the text a highlight marks, then the
/// user's comment on it, or the text of a note or a text box alone.
fn mark_text(mark: &Annotation) -> Option<(String, Option<String>)> {
    let line = |text: &Option<String>| {
        let text = text.as_deref()?.split_whitespace().collect::<Vec<_>>();
        (!text.is_empty()).then(|| text.join(" "))
    };
    match (line(&mark.selected_text), line(&mark.comment)) {
        (Some(marked), comment) => Some((marked, comment)),
        (None, comment) => Some((comment?, None)),
    }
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
                            .primary()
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
                        // The main button of a paper nothing can be
                        // searched for.
                        .when(!has_identifier, |button| button.primary())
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
