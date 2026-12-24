//! The menu a right click opens on a paper in the library, in the grid and
//! in the list. Each item calls the same workspace method as the inspector,
//! the command palette, or the paper's shortcut.

use std::rc::Rc;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme as _, IconName};
use gpui_kit::*;
use paper_engine::{CollectionNode, ItemKind, ItemRow, LookupStatus, Tag};

use crate::palette::Membership;
use crate::workspace::Workspace;
use crate::{
    AddDoiToPaper, AttachPdf, DeletePaper, EditPaper, FindPdf, KeepAsDocument, OpenBeside,
    OpenSelected, RenamePaper, RetryLookup,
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
                .icon(IconName::BookOpen)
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
                    .icon(Lucide::Columns2)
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
                    .icon(Lucide::FolderSearch)
                    .on_click(run(workspace, {
                        let id = id.clone();
                        move |this, _, cx| this.reveal_pdf(&id, cx)
                    })),
            )
            .item(
                PopupMenuItem::new("Copy PDF Path")
                    .icon(IconName::Copy)
                    .on_click(run(workspace, {
                        let id = id.clone();
                        move |this, _, cx| this.copy_pdf_path(&id, cx)
                    })),
            )
            .separator();
    } else {
        // The open access sources are searched by DOI.
        if item.doi.is_some() {
            menu = menu.item(
                PopupMenuItem::new("Find PDF")
                    .icon(Lucide::FileSearch)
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
                    .icon(Lucide::Paperclip)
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
            .icon(Lucide::PencilLine)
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
                .icon(Lucide::TextCursorInput)
                .action(Box::new(RenamePaper))
                .on_click(run(workspace, {
                    let id = id.clone();
                    move |this, window, cx| this.rename(&id, window, cx)
                })),
        );
    }
    // A PDF Paper could not identify needs its DOI, or can be kept as a
    // document; one whose lookup failed can try again. A document gets a
    // DOI if it is published later.
    if item.doi.is_none() {
        menu = menu.item(
            PopupMenuItem::new("Add DOI\u{2026}")
                .icon(Lucide::ScanSearch)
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
                    .icon(Lucide::FilePen)
                    .action(Box::new(KeepAsDocument))
                    .on_click(run(workspace, {
                        let id = id.clone();
                        move |this, window, cx| this.keep_as_document(&id, window, cx)
                    })),
            );
        }
    } else if item.lookup_status == LookupStatus::Failed {
        menu = menu.item(
            PopupMenuItem::new("Retry Lookup")
                .icon(Lucide::RotateCw)
                .action(Box::new(RetryLookup))
                .on_click(run(workspace, {
                    let id = id.clone();
                    move |this, _, cx| this.retry_lookup(&id, cx)
                })),
        );
    }
    menu = menu.item(
        PopupMenuItem::new(if item.favorite {
            "Remove from Favorites"
        } else {
            "Add to Favorites"
        })
        .icon(if item.favorite {
            IconName::StarOff
        } else {
            IconName::Star
        })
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
            .icon(if read {
                Lucide::CircleDot
            } else {
                Lucide::CircleCheck
            })
            .on_click(run(workspace, {
                let id = id.clone();
                move |this, _, _| this.set_read(&id, !read)
            })),
        );
    }

    menu = menu
        .separator()
        .submenu_with_icon(Some(Lucide::Folder.into()), "Collections", window, cx, {
            let (workspace, id) = (workspace.clone(), id.clone());
            let member: Vec<(CollectionNode, bool)> = collections
                .into_iter()
                .map(|node| {
                    let member = item.collection_ids.contains(&node.id);
                    (node, member)
                })
                .collect();
            move |menu, _, _| {
                let mut menu = menu.max_w(NAMES_MAX_WIDTH);
                for (node, member) in &member {
                    let change = Membership::Collection {
                        id: node.id.clone(),
                        add: !member,
                    };
                    menu = menu.item(
                        PopupMenuItem::new(node.name.clone())
                            .checked(*member)
                            .on_click(change_run(&workspace, &id, change)),
                    );
                }
                menu.separator().item(
                    PopupMenuItem::new("New Collection\u{2026}").on_click(change_run(
                        &workspace,
                        &id,
                        Membership::NewCollection,
                    )),
                )
            }
        })
        .submenu_with_icon(Some(Lucide::Tag.into()), "Tags", window, cx, {
            let (workspace, id) = (workspace.clone(), id.clone());
            let tagged: Vec<(Tag, bool)> = tags
                .into_iter()
                .map(|tag| {
                    let tagged = item.tag_ids.contains(&tag.id);
                    (tag, tagged)
                })
                .collect();
            move |menu, _, _| {
                let mut menu = menu.max_w(NAMES_MAX_WIDTH);
                for (tag, tagged) in &tagged {
                    let change = Membership::Tag {
                        name: tag.name.clone(),
                        add: !tagged,
                    };
                    menu = menu.item(
                        tag_item(tag)
                            .checked(*tagged)
                            .on_click(change_run(&workspace, &id, change)),
                    );
                }
                menu.separator()
                    .item(PopupMenuItem::new("New Tag\u{2026}").on_click(change_run(
                        &workspace,
                        &id,
                        Membership::NewTag,
                    )))
            }
        })
        .item(
            PopupMenuItem::new("Tag with Topics")
                .icon(Lucide::Sparkles)
                .on_click(run(workspace, {
                    let id = id.clone();
                    move |this, window, cx| this.tag_with_topics(vec![id.to_string()], window, cx)
                })),
        )
        .separator()
        .item(
            PopupMenuItem::new("Copy BibTeX")
                .icon(IconName::Copy)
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
                .icon(Lucide::Link)
                .on_click(run(workspace, move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(doi.clone()))
                })),
        );
    }
    menu.separator().item(
        PopupMenuItem::new("Delete\u{2026}")
            .icon(crate::icons::trash())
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
    let (name, color) = (
        SharedString::from(tag.name.clone()),
        tag.color.as_deref().and_then(crate::inspector::parse_hex),
    );
    PopupMenuItem::element({
        let name = name.clone();
        move |_, cx| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex_none()
                        .size(px(8.))
                        .rounded_full()
                        .bg(color.unwrap_or(cx.theme().muted_foreground)),
                )
                .child(name.clone())
        }
    })
    .accessibility_label(name)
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
