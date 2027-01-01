//! Lucide icons that gpui-kit's default bundle leaves out (license in
//! `assets/icons/LICENSE-LUCIDE`). Built into the binary, so they need no
//! asset source.

use std::borrow::Cow;

use gpui_kit::component::Icon;
use gpui_kit::{AssetSource, Result, SharedString, Styled as _};

use crate::theme::metrics;

/// An icon of a menu item, as large and as far from its label as in the
/// sidebar: the menu itself leaves a quarter rem, about half of it.
pub fn menu(icon: impl Into<Icon>) -> Icon {
    icon.into().size(metrics::ICON_SIZE).mr(metrics::TIGHT)
}

pub fn trash() -> Icon {
    Icon::default().data(include_bytes!("../assets/icons/trash.svg"))
}

pub fn circle_minus() -> Icon {
    Icon::default().data(include_bytes!("../assets/icons/circle-minus.svg"))
}

pub fn paintbrush() -> Icon {
    Icon::default().data(include_bytes!("../assets/icons/paintbrush.svg"))
}

// The Lucide icons of the window's tabs and sidebar that gpui-kit's default
// bundle leaves out. Add a name here before showing a `Lucide::Name` icon
// that is not in that bundle; without it the icon draws nothing.
gpui_kit::assets::icon_assets!(
    ShellIcons,
    [
        LibraryBig,
        CircleDot,
        Clock,
        FileX,
        Folder,
        FolderOpen,
        Tag,
        TableOfContents,
        Highlighter,
        StickyNote,
        PencilLine,
        Quote,
        Info,
        GalleryVertical,
        FileText,
        PanelLeft,
        PanelRight,
        Search,
        X,
        ListFilter,
        LayoutGrid,
        List,
        // The paper menu and its palette commands.
        Link,
        FolderPlus,
        FolderSearch,
        Sparkles,
        // The menus of the sidebar's collections and tags.
        FileDown,
        Palette,
        // Adding papers, and a paper's lookup and PDF.
        Import,
        FilePlus,
        FileSearch,
        Paperclip,
        RotateCw,
        ScanSearch,
        // Documents.
        FilePen,
        TextCursorInput,
        // Duplicate PDFs.
        Files,
        // Full screen.
        Fullscreen,
        // Side-by-side panes.
        Columns2,
        ArrowLeftRight,
        Presentation,
        // The reader's pinned boxes and text boxes.
        Pin,
        Type,
        // Copy as LaTeX.
        Sigma,
    ]
);

/// The app's asset source: the icons above, then gpui-kit's default bundle.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        match ShellIcons.load(path)? {
            Some(icon) => Ok(Some(icon)),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(ShellIcons.list(path)?);
        Ok(paths)
    }
}
