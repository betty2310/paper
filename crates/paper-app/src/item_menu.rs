//! The menu a right click opens on a paper in the library, in the grid and
//! in the list. Each item calls the same workspace method as the inspector,
//! the command palette, or the paper's shortcut.

use std::rc::Rc;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName};
use gpui_kit::*;
use paper_engine::{CollectionNode, ItemKind, ItemRow, LookupStatus, Tag};

use crate::palette::Membership;
use crate::theme::metrics;
use crate::workspace::Workspace;
use crate::{
    AddDoiToPaper, AttachPdf, DeletePaper, EditPaper, ExportPdf, FindPdf, KeepAsDocument,
    OpenBeside, OpenSelected, RenamePaper, RetryLookup,
};

/// The item that shows the PDF in the system's file manager.
pub const REVEAL_LABEL: &str = if cfg!(target_os = "macos") {
    "Show in Finder"
} else if cfg!(windows) {
    "Show in File Explorer"
} else {
    "Show in File Manager"
};

/// The same, in the palette, where no card says which file it means.
pub const REVEAL_PDF_COMMAND: &str = if cfg!(target_os = "macos") {
    "Show PDF in Finder"
} else if cfg!(windows) {
    "Show PDF in File Explorer"
} else {
    "Show PDF in File Manager"
};

/// The Collections and Tags submenus list the user's names, which can be
/// long. Past this width a name ends in an ellipsis, so the submenu opens
/// beside the menu and does not cover the library.
const NAMES_MAX_WIDTH: Pixels = px(320.);

/// Whether the paper counts as read: its PDF was opened, the same rule as
/// the Unread list.
pub fn is_read(item: &ItemRow) -> bool {
    item.last_page.is_some()
}

/// What the menu shows, read from the workspace when the menu opens.
pub struct Facts {
    pub item: ItemRow,
    pub collections: Vec<CollectionNode>,
    pub tags: Vec<Tag>,
    /// Whether Paper is looking for the paper's PDF now.
    pub searching: bool,
    /// The item that opens it beside the PDF read last, if any.
    pub beside: Option<String>,
}

/// Whether a failed lookup can run again: by the paper's DOI, or by working
/// out again which paper its PDF is.
pub fn can_retry(item: &ItemRow) -> bool {
    item.lookup_status == LookupStatus::Failed && (item.doi.is_some() || item.has_pdf)
}

/// The collections and tags of the library, each with whether one paper
/// has it. A click on a name adds the paper to it or takes it out.
pub struct Labels {
    /// The paper.
    pub id: SharedString,
    pub collections: Vec<(CollectionNode, bool)>,
    pub tags: Vec<(Tag, bool)>,
}

impl Labels {
    /// The collections, then the tags, each under its name: the menu of
    /// the inspector's Add chip.
    pub fn build(&self, menu: PopupMenu, workspace: &WeakEntity<Workspace>) -> PopupMenu {
        let menu = menu.max_w(NAMES_MAX_WIDTH).label("Collections");
        let menu = self.collections(menu, workspace);
        self.tags(menu.separator().label("Tags"), workspace)
    }

    fn collections(&self, mut menu: PopupMenu, workspace: &WeakEntity<Workspace>) -> PopupMenu {
        for (node, member) in &self.collections {
            let change = Membership::Collection {
                id: node.id.clone(),
                add: !member,
            };
            menu = menu.item(
                PopupMenuItem::new(node.name.clone())
                    .checked(*member)
                    .on_click(change_run(workspace, &self.id, change)),
            );
        }
        menu.separator().item(
            PopupMenuItem::new("New Collection\u{2026}").on_click(change_run(
                workspace,
                &self.id,
                Membership::NewCollection,
            )),
        )
    }

    fn tags(&self, mut menu: PopupMenu, workspace: &WeakEntity<Workspace>) -> PopupMenu {
        for (tag, tagged) in &self.tags {
            let change = Membership::Tag {
                name: tag.name.clone(),
                add: !tagged,
            };
            menu = menu.item(
                tag_item(tag)
                    .checked(*tagged)
                    .on_click(change_run(workspace, &self.id, change)),
            );
        }
        menu.separator()
            .item(marked_item("New Tag\u{2026}", plus).on_click(change_run(
                workspace,
                &self.id,
                Membership::NewTag,
            )))
    }
}

/// The menu of one paper.
pub fn build(
    menu: PopupMenu,
    facts: Facts,
    workspace: &WeakEntity<Workspace>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let Facts {
        item,
        collections,
        tags,
        searching,
        beside,
    } = facts;
    let id: SharedString = item.id.clone().into();
    let mut menu = menu;

    if item.has_pdf {
        menu = menu.item(
            PopupMenuItem::new("Open")
                .icon(crate::icons::menu(IconName::BookOpen))
                // Return opens the selected paper, and the right click
                // selected this one.
                .action(Box::new(OpenSelected))
                .on_click(run(workspace, {
                    let id = id.clone();
                    move |this, _, cx| this.show_item(&id, cx)
                })),
        );
        if let Some(label) = beside {
            menu = menu.item(
                PopupMenuItem::new(label)
                    .icon(crate::icons::menu(Lucide::Columns2))
                    .action(Box::new(OpenBeside))
                    .on_click(run(workspace, {
                        let id = id.clone();
                        move |this, _, cx| this.open_beside(&id, cx)
                    })),
            );
        }
        menu = menu
            .item(
                PopupMenuItem::new(REVEAL_LABEL)
                    .icon(crate::icons::menu(Lucide::FolderSearch))
                    .on_click(run(workspace, {
                        let id = id.clone();
                        move |this, _, cx| this.reveal_pdf(&id, cx)
                    })),
            )
            .item(
                PopupMenuItem::new("Copy PDF Path")
                    .icon(crate::icons::menu(IconName::Copy))
                    .on_click(run(workspace, {
                        let id = id.clone();
                        move |this, _, cx| this.copy_pdf_path(&id, cx)
                    })),
            )
            .item(
                PopupMenuItem::new("Export PDF with Annotations\u{2026}")
                    .icon(crate::icons::menu(Lucide::FileDown))
                    .action(Box::new(ExportPdf))
                    .on_click(run(workspace, {
                        let item = item.clone();
                        move |this, window, cx| this.export_pdf(&item, window, cx)
                    })),
            )
            .separator();
    } else {
        // The open access sources are searched by DOI.
        if item.doi.is_some() {
            menu = menu.item(
                PopupMenuItem::new("Find PDF")
                    .icon(crate::icons::menu(Lucide::FileSearch))
                    .action(Box::new(FindPdf))
                    .disabled(searching || item.lookup_status == LookupStatus::Pending)
                    .on_click(run(workspace, {
                        let id = id.clone();
                        move |this, _, cx| this.find_pdf(&id, cx)
                    })),
            );
        }
        menu = menu
            .item(
                PopupMenuItem::new("Attach PDF\u{2026}")
                    .icon(crate::icons::menu(Lucide::Paperclip))
                    .action(Box::new(AttachPdf))
                    .on_click(run(workspace, {
                        let id = id.clone();
                        move |this, window, cx| this.attach_pdf(&id, window, cx)
                    })),
            )
            .separator();
    }

    let read = is_read(&item);
    menu = menu.item(
        PopupMenuItem::new("Edit Details\u{2026}")
            .icon(crate::icons::menu(Lucide::PencilLine))
            .action(Box::new(EditPaper))
            .on_click(run(workspace, {
                let id = id.clone();
                move |this, window, cx| this.edit_paper(&id, window, cx)
            })),
    );
    // A document is often named after its file at first.
    if item.kind == ItemKind::Document {
        menu = menu.item(
            PopupMenuItem::new("Rename\u{2026}")
                .icon(crate::icons::menu(Lucide::TextCursorInput))
                .action(Box::new(RenamePaper))
                .on_click(run(workspace, {
                    let id = id.clone();
                    move |this, window, cx| this.rename(&id, window, cx)
                })),
        );
    }
    if can_retry(&item) {
        menu = menu.item(
            PopupMenuItem::new("Retry Lookup")
                .icon(crate::icons::menu(Lucide::RotateCw))
                .action(Box::new(RetryLookup))
                .on_click(run(workspace, {
                    let id = id.clone();
                    move |this, _, cx| this.retry_lookup(&id, cx)
                })),
        );
    }
    // A PDF Paper could not identify needs its DOI, or can be kept as a
    // document. A document gets a DOI if it is published later.
    if item.doi.is_none() {
        menu = menu.item(
            PopupMenuItem::new("Add DOI\u{2026}")
                .icon(crate::icons::menu(Lucide::ScanSearch))
                .action(Box::new(AddDoiToPaper))
                .disabled(item.lookup_status == LookupStatus::Pending)
                .on_click(run(workspace, {
                    let id = id.clone();
                    move |this, window, cx| this.ask_doi(&id, window, cx)
                })),
        );
        if item.lookup_status == LookupStatus::Failed {
            menu = menu.item(
                PopupMenuItem::new("Keep as Document")
                    .icon(crate::icons::menu(Lucide::FilePen))
                    .action(Box::new(KeepAsDocument))
                    .on_click(run(workspace, {
                        let id = id.clone();
                        move |this, window, cx| this.keep_as_document(&id, window, cx)
                    })),
            );
        }
    }
    menu = menu.item(
        PopupMenuItem::new(if item.favorite {
            "Remove from Favorites"
        } else {
            "Add to Favorites"
        })
        .icon(crate::icons::menu(if item.favorite {
            IconName::StarOff
        } else {
            IconName::Star
        }))
        .on_click(run(workspace, {
            let (id, favorite) = (id.clone(), item.favorite);
            move |this, _, cx| this.set_favorite(&id, !favorite, cx)
        })),
    );
    if item.has_pdf {
        menu = menu.item(
            PopupMenuItem::new(if read {
                "Mark as Unread"
            } else {
                "Mark as Read"
            })
            .icon(crate::icons::menu(if read {
                Lucide::CircleDot
            } else {
                Lucide::CircleCheck
            }))
            .on_click(run(workspace, {
                let id = id.clone();
                move |this, _, _| this.set_read(&id, !read)
            })),
        );
    }

    let labels = Rc::new(Labels {
        id: id.clone(),
        collections: collections
            .into_iter()
            .map(|node| {
                let member = item.collection_ids.contains(&node.id);
                (node, member)
            })
            .collect(),
        tags: tags
            .into_iter()
            .map(|tag| {
                let tagged = item.tag_ids.contains(&tag.id);
                (tag, tagged)
            })
            .collect(),
    });
    menu = menu
        .separator()
        .submenu_with_icon(
            Some(crate::icons::menu(Lucide::Folder)),
            "Collections",
            window,
            cx,
            {
                let (workspace, labels) = (workspace.clone(), labels.clone());
                move |menu, _, _| labels.collections(menu.max_w(NAMES_MAX_WIDTH), &workspace)
            },
        )
        .submenu_with_icon(Some(crate::icons::menu(Lucide::Tag)), "Tags", window, cx, {
            let (workspace, labels) = (workspace.clone(), labels.clone());
            move |menu, _, _| labels.tags(menu.max_w(NAMES_MAX_WIDTH), &workspace)
        })
        .item(
            PopupMenuItem::new("Tag with Topics")
                .icon(crate::icons::menu(Lucide::Sparkles))
                .on_click(run(workspace, {
                    let id = id.clone();
                    move |this, window, cx| this.tag_with_topics(vec![id.to_string()], window, cx)
                })),
        )
        .separator()
        .item(
            PopupMenuItem::new("Copy BibTeX")
                .icon(crate::icons::menu(IconName::Copy))
                // As in the inspector: a paper still being looked up has
                // no metadata to cite yet.
                .disabled(item.lookup_status == LookupStatus::Pending)
                .on_click(run(workspace, {
                    let id = id.clone();
                    move |this, _, cx| this.copy_bibtex(&id, cx)
                })),
        );
    if let Some(doi) = item.doi.clone() {
        menu = menu.item(
            PopupMenuItem::new("Copy DOI")
                .icon(crate::icons::menu(Lucide::Link))
                .on_click(run(workspace, move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(doi.clone()))
                })),
        );
    }
    menu.separator().item(
        PopupMenuItem::new("Delete\u{2026}")
            .icon(crate::icons::menu(crate::icons::trash()))
            .danger()
            .action(Box::new(DeletePaper))
            .on_click(run(workspace, {
                let item = item.clone();
                move |this, window, cx| this.ask_delete(&item, window, cx)
            })),
    )
}

/// A tag's row: its color dot, as in the sidebar, then its name.
fn tag_item(tag: &Tag) -> PopupMenuItem {
    let color = tag.color.clone();
    marked_item(tag.name.clone(), move |cx| {
        let color = crate::theme::tag_color(color.as_deref(), cx);
        dot(color.unwrap_or(cx.theme().muted_foreground))
    })
}

/// The mark of a row that adds a name to the list over it.
fn plus(_: &App) -> AnyElement {
    Icon::new(IconName::Plus)
        .size(metrics::ICON_SIZE)
        .into_any_element()
}

/// A tag's color dot, in a box as large as an icon.
pub fn dot(color: Hsla) -> AnyElement {
    div()
        .flex_none()
        .size(metrics::ICON_SIZE)
        .flex()
        .items_center()
        .justify_center()
        .child(div().size(metrics::TAG_DOT).rounded_full().bg(color))
        .into_any_element()
}

/// A row that starts with `mark`, for a menu whose rows also show a check:
/// the check takes the place of an item's own icon.
pub fn marked_item(
    label: impl Into<SharedString>,
    mark: impl Fn(&App) -> AnyElement + 'static,
) -> PopupMenuItem {
    let label = label.into();
    PopupMenuItem::element({
        let label = label.clone();
        move |_, cx| {
            div()
                .min_w_0()
                .flex()
                .items_center()
                .gap(metrics::GAP)
                .child(mark(cx))
                .child(div().min_w_0().truncate().child(label.clone()))
        }
    })
    .accessibility_label(label)
}

fn change_run(
    workspace: &WeakEntity<Workspace>,
    id: &SharedString,
    change: Membership,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let id = id.clone();
    run(workspace, move |this, window, cx| {
        this.change_membership(&id, &change, window, cx)
    })
}

/// A click handler that runs `f` on the workspace once the menu has closed,
/// so a dialog it opens takes the focus the menu gives back.
pub fn run(
    workspace: &WeakEntity<Workspace>,
    f: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + 'static,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let (workspace, f) = (workspace.clone(), Rc::new(f));
    move |_, window, cx| {
        let (workspace, f) = (workspace.clone(), f.clone());
        window.defer(cx, move |window, cx| {
            _ = workspace.update(cx, |this, cx| f(this, window, cx));
        });
    }
}
