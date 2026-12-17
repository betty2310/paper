//! The menu a right click opens on a collection or a tag in the library's
//! sidebar. The command palette offers the same commands for the collection
//! or tag the library shows.

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::*;
use paper_engine::{Scope, Tag};

use crate::item_menu::run;
use crate::theme::TAG_COLORS;
use crate::workspace::Workspace;

/// What a sidebar menu or the palette does to a collection or a tag.
#[derive(Clone)]
pub enum SidebarCommand {
    /// Shows a name field for a new collection, in `parent` or at the top.
    NewCollection { parent: Option<String> },
    /// Shows a name field in place of the collection's or the tag's row.
    Rename(Scope),
    /// Asks, then deletes the collection with its subcollections, or takes
    /// the tag off its papers. The papers stay in the library.
    Delete(Scope),
    /// Writes the BibTeX of the papers in the collection to a `.bib` file.
    ExportBibtex { collection: String },
    /// Asks Jev for the topics of each paper in the collection.
    TagWithTopics { collection: String },
    /// Sets the tag's color, or clears it with `None`.
    SetTagColor {
        tag: String,
        color: Option<&'static str>,
    },
}

/// The menu of a collection's row.
pub fn collection_menu(menu: PopupMenu, id: &str, workspace: &WeakEntity<Workspace>) -> PopupMenu {
    let id = id.to_string();
    let scope = Scope::Collection { id: id.clone() };
    menu.item(
        PopupMenuItem::new("New Subcollection")
            .icon(Lucide::FolderPlus)
            .on_click(command(
                workspace,
                SidebarCommand::NewCollection {
                    parent: Some(id.clone()),
                },
            )),
    )
    .separator()
    .item(
        PopupMenuItem::new("Export BibTeX\u{2026}")
            .icon(Lucide::FileDown)
            .on_click(command(
                workspace,
                SidebarCommand::ExportBibtex {
                    collection: id.clone(),
                },
            )),
    )
    .item(
        PopupMenuItem::new("Tag with Topics")
            .icon(Lucide::Sparkles)
            .on_click(command(
                workspace,
                SidebarCommand::TagWithTopics { collection: id },
            )),
    )
    .separator()
    .item(
        PopupMenuItem::new("Rename")
            .icon(Lucide::PencilLine)
            .on_click(command(workspace, SidebarCommand::Rename(scope.clone()))),
    )
    .item(
        PopupMenuItem::new("Delete Collection\u{2026}")
            .icon(crate::icons::trash())
            .danger()
            .on_click(command(workspace, SidebarCommand::Delete(scope))),
    )
}

/// The menu of a tag's row. Its Color submenu checks the tag's color.
pub fn tag_menu(
    menu: PopupMenu,
    tag: &Tag,
    workspace: &WeakEntity<Workspace>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let scope = Scope::Tag { id: tag.id.clone() };
    let (id, current) = (tag.id.clone(), tag.color.clone());
    let workspace_for_colors = workspace.clone();
    menu.item(
        PopupMenuItem::new("Rename")
            .icon(Lucide::PencilLine)
            .on_click(command(workspace, SidebarCommand::Rename(scope.clone()))),
    )
    .submenu_with_icon(
        Some(Lucide::Palette.into()),
        "Color",
        window,
        cx,
        move |mut menu, _, _| {
            let set = |color| {
                command(
                    &workspace_for_colors,
                    SidebarCommand::SetTagColor {
                        tag: id.clone(),
                        color,
                    },
                )
            };
            menu = menu.item(
                swatch("None", None)
                    .checked(current.is_none())
                    .on_click(set(None)),
            );
            for (name, hex) in TAG_COLORS {
                let picked = current
                    .as_deref()
                    .is_some_and(|color| color.eq_ignore_ascii_case(hex));
                menu = menu.item(
                    swatch(name, Some(hex))
                        .checked(picked)
                        .on_click(set(Some(hex))),
                );
            }
            menu
        },
    )
    .separator()
    .item(
        PopupMenuItem::new("Delete Tag\u{2026}")
            .icon(crate::icons::trash())
            .danger()
            .on_click(command(workspace, SidebarCommand::Delete(scope))),
    )
}

/// A color's row: its dot, as the sidebar shows it, then its name. No
/// color gets the dot of a tag without one.
fn swatch(name: &'static str, hex: Option<&'static str>) -> PopupMenuItem {
    let color = hex.and_then(crate::inspector::parse_hex);
    PopupMenuItem::element(move |_, cx| {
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
            .child(name)
    })
    .accessibility_label(name)
}

fn command(
    workspace: &WeakEntity<Workspace>,
    command: SidebarCommand,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    run(workspace, move |this, window, cx| {
        this.run_sidebar_command(&command, window, cx)
    })
}
