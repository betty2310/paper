//! Paper's desktop app in GPUI: the library and the PDF reader.
//!
//! Usage: paper-app [<library dir>] [<pdf>...] [--capture <png>] [--bench <seconds> [--out <json>]]
//!
//! PDFs on the command line open in tabs, as a PDF opened from Finder does
//! (see `open_files`). The Windows file association and the Linux desktop
//! entry start the app this way.
//!
//! `PAPER_SETTINGS_DIR` replaces the folder of `settings.json`, so test runs
//! leave the user's settings and recent libraries alone.
//!
//! Without a library folder, the app opens `PAPER_LIBRARY`, then the most
//! recent library, and with none it creates `Paper Library` in the user's
//! Documents folder. A folder that holds no library yet becomes a new one.
//!
//! `--bench` needs the `bench` feature and `--capture` the `capture` feature.
//!
//! PDFium is a shared library beside the app. The app looks for it in
//! `PAPER_PDFIUM_DIR`, then next to the executable, then in `../lib/paper` (the
//! Linux package), then in the app bundle's `Frameworks` folder. Without it,
//! the library works and reader tabs say that PDFium is missing.

// A release build on Windows opens no console window next to the app.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod add_doi;
#[cfg(feature = "bench")]
mod bench;
mod cards;
mod events;
mod icons;
mod inspector;
mod item_menu;
mod markup;
mod notes;
mod open_files;
mod palette;
mod paper_dialogs;
mod previews;
mod progress;
mod reader;
mod references;
mod settings;
mod sidebar_menu;
mod theme;
mod update;
mod window_frame;
mod works;
mod workspace;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::base::actions::{SelectDown, SelectLeft, SelectRight, SelectUp};
use gpui_kit::component::TitleBar;
use gpui_kit::*;
use paper_engine::{Engine, EngineOptions};
use paper_pdf::Pdf;

actions!(
    paper,
    [
        Quit,
        /// Closes the pane in use of a split, else the tab.
        CloseTab,
        OpenSelected,
        /// Opens the library's selected paper beside the PDF read last.
        OpenBeside,
        /// Finds a paper to show beside the PDF in front.
        ChooseBeside,
        /// Shows the PDF in front twice, side by side.
        SplitRight,
        /// Puts the other pane of a split in use.
        SwitchPane,
        SwapPanes,
        /// Gives the other PDF of a split a tab of its own.
        SeparatePanes,
        Find,
        NextTab,
        PreviousTab,
        ZoomIn,
        ZoomOut,
        FitWidth,
        Present,
        ToggleLeftPanel,
        ToggleRightPanel,
        /// Makes the window fill the screen, or ends that.
        ToggleFullScreen,
        CopySelection,
        /// Copies the selected formula as LaTeX source.
        CopyAsLatex,
        HighlightSelection,
        OpenSettings,
        /// Checks for a new version at once.
        CheckForUpdates,
        /// Finds papers and runs commands.
        ToggleCommandPalette,
        /// The palette with only its commands.
        ShowCommands,
        /// Adds a paper by its DOI, doi.org link, or arXiv ID.
        AddByDoi,
        /// Asks for PDFs and opens each in a tab, as a document when the
        /// library does not have it yet.
        OpenPdf,
        /// Asks for PDFs and adds a paper for each.
        ImportPdfs,
        /// Adds a document: any PDF with no DOI, from the file and a name.
        NewPaper,
        /// Asks, then merges the items that hold the same PDF.
        MergeDuplicates,
        /// Shows the PDF's note rendered, or back in its editor.
        ToggleNotePreview,
        // What the paper menu and the palette do to the selected paper, or
        // to the paper of the reader tab in front.
        /// Edits the paper's title, authors, year, venue, and DOI.
        EditPaper,
        /// Asks, then deletes the paper from the library.
        DeletePaper,
        ToggleFavorite,
        ToggleRead,
        CopyBibtex,
        CopyDoi,
        /// Shows the paper's PDF in Finder or the system's file manager.
        RevealPdf,
        /// Asks where to save a copy of the PDF with its highlights, notes,
        /// and text boxes in it.
        ExportPdf,
        /// Searches the open access sources for the paper's PDF again.
        FindPdf,
        /// Asks for a PDF and attaches it to the paper.
        AttachPdf,
        /// Looks the paper up again by its DOI or arXiv ID.
        RetryLookup,
        /// Asks for the paper's DOI, then looks the paper up by it.
        AddDoiToPaper,
        /// Keeps a PDF Paper could not identify as a document.
        KeepAsDocument,
        /// Asks for the item's new title.
        RenamePaper,
        /// Asks Jev which of the library's topics the paper is about, and
        /// tags it with them.
        TagWithTopics,
        /// Shows a name field for a new collection in the sidebar.
        NewCollection
    ]
);

/// What the command line asked for besides the library.
pub struct Launch {
    pub capture: Option<PathBuf>,
    #[cfg(feature = "bench")]
    pub bench: Option<bench::BenchOptions>,
    /// The first statement of `main`, for the startup time.
    #[cfg_attr(not(feature = "bench"), allow(dead_code))]
    pub started: Instant,
    /// PDFs to open: from the command line, then each one the system asks
    /// the running app to open.
    pub opened: async_channel::Receiver<PathBuf>,
}

const USAGE: &str = "usage: paper-app [<library dir>] [<pdf>...] [--capture <png>] [--bench <seconds> [--out <json>]]";

fn main() {
    let started = Instant::now();
    let mut args = std::env::args().skip(1);
    let mut library = None;
    let (to_open, opened) = async_channel::unbounded();
    let mut launch = Launch {
        capture: None,
        #[cfg(feature = "bench")]
        bench: None,
        started,
        opened,
    };
    while let Some(flag) = args.next() {
        if !flag.starts_with("--") {
            let path = PathBuf::from(flag);
            if open_files::is_pdf(&path) && path.is_file() {
                _ = to_open.try_send(path);
            } else if library.replace(path).is_some() {
                eprintln!("{USAGE}");
                std::process::exit(2);
            }
            continue;
        }
        let value = args.next().unwrap_or_else(|| {
            eprintln!("{USAGE}");
            std::process::exit(2);
        });
        match flag.as_str() {
            "--capture" => launch.capture = Some(PathBuf::from(value)),
            #[cfg(feature = "bench")]
            "--bench" => {
                let seconds = value.parse().unwrap_or_else(|_| {
                    eprintln!("--bench takes seconds, not {value:?}");
                    std::process::exit(2);
                });
                let out = launch.bench.take().and_then(|bench| bench.out);
                launch.bench = Some(bench::BenchOptions { seconds, out });
            }
            #[cfg(feature = "bench")]
            "--out" => {
                let seconds = launch.bench.as_ref().map_or(3., |bench| bench.seconds);
                launch.bench = Some(bench::BenchOptions {
                    seconds,
                    out: Some(PathBuf::from(value)),
                });
            }
            _ => {
                eprintln!("{USAGE}");
                std::process::exit(2);
            }
        }
    }
    // Test runs keep their own settings file, and with it the recent list.
    let settings_dir = std::env::var_os("PAPER_SETTINGS_DIR").map(PathBuf::from);
    let recent = match &settings_dir {
        Some(dir) => paper_engine::recent_libraries_in(dir),
        None => paper_engine::recent_libraries(),
    };
    let library = library
        .or_else(|| std::env::var_os("PAPER_LIBRARY").map(PathBuf::from))
        .or_else(|| recent.first().map(PathBuf::from))
        .unwrap_or_else(default_library);
    // The recent list keeps the full path, which works from any folder.
    let library = std::fs::canonicalize(&library).unwrap_or(library);
    let options = EngineOptions {
        settings_dir,
        ..EngineOptions::default()
    };
    let opened = if paper_engine::is_library(&library) {
        Engine::open_library_with(&library, options)
    } else {
        Engine::create_library_with(&library, options)
    };
    let engine = match opened {
        Ok(engine) => Arc::new(engine),
        Err(error) => {
            eprintln!("paper-app: cannot open {}: {error}", library.display());
            std::process::exit(1);
        }
    };
    let pdf = start_pdfium();
    // A capture or a measurement must not use the network by itself.
    let may_poll = launch.capture.is_none();
    #[cfg(feature = "bench")]
    let may_poll = may_poll && launch.bench.is_none();

    // Off the main thread, so the window does not wait for `reg.exe`.
    #[cfg(windows)]
    std::thread::spawn(open_files::register_pdf_handler);

    // Only the platform exposes the idle pointer control for presentations.
    let platform = gpui_kit::platform::current_platform(false);
    let app = Application::with_platform(platform.clone()).with_assets(icons::Assets);
    // macOS sends PDFs opened from Finder or dropped on the Dock icon here,
    // at launch and while the app runs.
    app.on_open_urls(move |urls| {
        for path in urls.iter().filter_map(|url| open_files::path_from_url(url)) {
            _ = to_open.try_send(path);
        }
    });
    app.run(move |cx| {
        gpui_kit::init(cx);
        works::init(engine.clone(), cx);
        update::init(engine.clone(), may_poll, cx);
        init_menus(cx);
        let saved = engine.settings();
        cx.set_global(theme::ThemeChoice::new(
            saved.theme_mode.as_deref(),
            saved.light_theme.clone(),
            saved.dark_theme.clone(),
        ));
        cx.set_global(theme::Fonts {
            title: saved.title_font,
            interface: saved.interface_font,
        });
        let library = engine.clone();
        cx.on_action(move |_: &OpenSettings, cx| settings::open(library.clone(), cx));
        // Closing the library window quits; closing Settings does not.
        cx.on_window_closed(|cx, id| {
            if !settings::is_settings_window(id, cx) {
                cx.quit();
            }
        })
        .detach();
        let (bounds, display_id) = window_frame::restored(saved.window, cx);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(bounds),
                display_id,
                titlebar: Some(TitlebarOptions {
                    title: Some("Paper".into()),
                    appears_transparent: true,
                    // The buttons are 14 px tall, so this centers them on
                    // the 44 px top row, where the sidebar button sits.
                    traffic_light_position: Some(point(px(18.), px(15.))),
                }),
                window_background: theme::LIBRARY_WINDOW_BACKGROUND,
                window_min_size: Some(theme::metrics::WINDOW_MIN_SIZE),
                // Linux desktops match the window to paper.desktop and
                // its icon by this ID.
                app_id: Some("paper".into()),
                ..TitleBar::window_options()
            },
            cx,
            move |window, cx| {
                theme::follow_system(window, cx);
                window.defer(cx, theme::show_window_blur);
                cx.new(|cx| workspace::Workspace::new(engine, pdf, launch, platform, window, cx))
            },
        )
        .detach_and_log_err(cx);
    });
}

/// Where a first launch puts the library: `Paper Library` in Documents, or
/// in the home folder when the system names no Documents folder.
fn default_library() -> PathBuf {
    let dirs = directories::UserDirs::new();
    dirs.as_ref()
        .and_then(|dirs| dirs.document_dir())
        .or_else(|| dirs.as_ref().map(|dirs| dirs.home_dir()))
        .map_or_else(
            || PathBuf::from("Paper Library"),
            |dir| dir.join("Paper Library"),
        )
}

/// Starts the PDFium worker from the first folder that holds the library.
fn start_pdfium() -> Option<Pdf> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf));
    let candidates = std::env::var_os("PAPER_PDFIUM_DIR")
        .map(PathBuf::from)
        .into_iter()
        .chain(exe_dir.clone())
        .chain(exe_dir.clone().map(|dir| dir.join("../lib/paper")))
        .chain(exe_dir.map(|dir| dir.join("../Frameworks")));
    let mut errors = Vec::new();
    for dir in candidates {
        match Pdf::start(&dir) {
            Ok(pdf) => return Some(pdf),
            Err(error) => errors.push(error.to_string()),
        }
    }
    eprintln!("paper-app: no PDFium library: {}", errors.join("; "));
    None
}

/// A shortcut with the platform's main modifier: ⌘ on macOS, Ctrl on
/// Windows and Linux. GPUI's `secondary-` does this only for keymaps that
/// name their system, not in `KeyBinding::new`.
macro_rules! primary {
    ($key:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $key)
        } else {
            concat!("ctrl-", $key)
        }
    };
}

/// The app menu. macOS shows it in its menu bar as a real NSMenu, with the
/// shortcuts next to the items.
fn init_menus(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.bind_keys(key_bindings());
    cx.set_menus([
        Menu::new("Paper").items([
            MenuItem::action("Settings…", OpenSettings),
            MenuItem::action("Check for Updates…", CheckForUpdates),
            MenuItem::separator(),
            MenuItem::action("Quit Paper", Quit),
        ]),
        Menu::new("File").items([
            MenuItem::action("Open…", OpenPdf),
            MenuItem::action("Add Paper by DOI…", AddByDoi),
            MenuItem::action("New Document…", NewPaper),
            MenuItem::action("Import PDFs…", ImportPdfs),
            MenuItem::action("Merge Duplicate PDFs…", MergeDuplicates),
            MenuItem::action("New Collection", NewCollection),
            MenuItem::action("Open Paper", OpenSelected),
            MenuItem::action("Open Paper Beside", OpenBeside),
            MenuItem::separator(),
            MenuItem::action("Edit Paper Details…", EditPaper),
            MenuItem::action("Add DOI…", AddDoiToPaper),
            MenuItem::action("Keep as Document", KeepAsDocument),
            MenuItem::action("Retry Lookup", RetryLookup),
            MenuItem::action("Find PDF", FindPdf),
            MenuItem::action("Attach PDF…", AttachPdf),
            MenuItem::action("Export PDF with Annotations…", ExportPdf),
            MenuItem::action("Tag with Topics", TagWithTopics),
            MenuItem::action("Delete Paper…", DeletePaper),
            MenuItem::separator(),
            MenuItem::action("Close Tab", CloseTab),
        ]),
        Menu::new("Edit").items([
            MenuItem::action("Copy", CopySelection),
            MenuItem::action("Copy as LaTeX", CopyAsLatex),
            MenuItem::action("Select All", reader::SelectAll),
            MenuItem::separator(),
            MenuItem::action("Highlight Selection", HighlightSelection),
            MenuItem::action("Pin a Box", reader::PinBox),
            MenuItem::action("Add Text Box", reader::AddTextBox),
            MenuItem::separator(),
            MenuItem::action("Find", Find),
            MenuItem::action("Find Next", reader::FindNext),
            MenuItem::action("Find Previous", reader::FindPrevious),
        ]),
        Menu::new("View").items(view_menu()),
        Menu::new("Go").items([
            MenuItem::action("Back", reader::GoBack),
            MenuItem::action("Forward", reader::GoForward),
            MenuItem::separator(),
            MenuItem::action("Go to Page…", reader::GoToPage),
        ]),
        Menu::new("Window").items([
            MenuItem::action("Show Next Tab", NextTab),
            MenuItem::action("Show Previous Tab", PreviousTab),
        ]),
    ]);
}

fn view_menu() -> Vec<MenuItem> {
    let mut items = vec![
        MenuItem::action("Command Palette", ToggleCommandPalette),
        MenuItem::separator(),
        MenuItem::action("Zoom In", ZoomIn),
        MenuItem::action("Zoom Out", ZoomOut),
        MenuItem::action("Fit Width", FitWidth),
        MenuItem::action("Present", Present),
        MenuItem::separator(),
        MenuItem::action("Split Right", SplitRight),
        MenuItem::action("Choose a Paper Beside…", ChooseBeside),
        MenuItem::action("Switch Pane", SwitchPane),
        MenuItem::separator(),
        MenuItem::action("Toggle Sidebar", ToggleLeftPanel),
        MenuItem::submenu(Menu::new("Reader Sidebar").items(
            workspace::ReaderPanel::ALL.map(|panel| MenuItem::action(panel.label(), panel)),
        )),
        MenuItem::action("Toggle Inspector", ToggleRightPanel),
        MenuItem::action("Toggle Note Preview", ToggleNotePreview),
    ];
    // AppKit adds its own Enter Full Screen item, with the system's
    // shortcut, when no item calls `toggleFullScreen:`. A GPUI item cannot
    // call it, so on macOS a Paper item would show beside AppKit's.
    if !cfg!(target_os = "macos") {
        items.extend([
            MenuItem::separator(),
            MenuItem::action("Toggle Full Screen", ToggleFullScreen),
        ]);
    }
    items
}

/// Every shortcut, with the platform's main modifier.
fn key_bindings() -> Vec<KeyBinding> {
    let mut bindings = vec![
        KeyBinding::new(primary!("q"), Quit, None),
        KeyBinding::new(primary!(","), OpenSettings, None),
        KeyBinding::new(primary!("w"), CloseTab, None),
        // Not in a text field: GPUI ranks a binding without a context
        // above the field's own Return, which then never fires.
        KeyBinding::new("enter", OpenSelected, Some("!Input")),
        KeyBinding::new(primary!("enter"), OpenBeside, Some("!Input")),
        KeyBinding::new("left", SelectLeft, Some(workspace::LIBRARY_CONTEXT)),
        KeyBinding::new("right", SelectRight, Some(workspace::LIBRARY_CONTEXT)),
        KeyBinding::new("up", SelectUp, Some(workspace::LIBRARY_CONTEXT)),
        KeyBinding::new("down", SelectDown, Some(workspace::LIBRARY_CONTEXT)),
        KeyBinding::new(primary!("\\"), SplitRight, None),
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-alt-\\"
            } else {
                "f6"
            },
            SwitchPane,
            None,
        ),
        KeyBinding::new(primary!("f"), Find, None),
        KeyBinding::new(primary!("}"), NextTab, None),
        KeyBinding::new(primary!("{"), PreviousTab, None),
        KeyBinding::new("ctrl-tab", NextTab, None),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, None),
        KeyBinding::new(primary!("="), ZoomIn, None),
        KeyBinding::new(primary!("+"), ZoomIn, None),
        KeyBinding::new(primary!("-"), ZoomOut, None),
        KeyBinding::new(primary!("0"), FitWidth, None),
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-shift-f"
            } else {
                "f5"
            },
            Present,
            None,
        ),
        KeyBinding::new(primary!("b"), ToggleLeftPanel, None),
        KeyBinding::new(primary!("alt-b"), ToggleRightPanel, None),
        KeyBinding::new(primary!("alt-2"), workspace::ReaderPanel::Pages, None),
        KeyBinding::new(primary!("alt-3"), workspace::ReaderPanel::Contents, None),
        KeyBinding::new(primary!("alt-4"), workspace::ReaderPanel::Highlights, None),
        KeyBinding::new(primary!("alt-5"), workspace::ReaderPanel::Notes, None),
        KeyBinding::new(primary!("alt-6"), workspace::ReaderPanel::References, None),
        KeyBinding::new(primary!("alt-7"), workspace::ReaderPanel::Details, None),
        KeyBinding::new(primary!("c"), CopySelection, None),
        KeyBinding::new(primary!("alt-c"), CopyAsLatex, None),
        KeyBinding::new(primary!("shift-h"), HighlightSelection, None),
        KeyBinding::new(primary!("k"), ToggleCommandPalette, None),
        KeyBinding::new(primary!("shift-p"), ShowCommands, None),
        KeyBinding::new(primary!("l"), AddByDoi, None),
        KeyBinding::new(primary!("o"), OpenPdf, None),
        KeyBinding::new(primary!("shift-i"), ImportPdfs, None),
        KeyBinding::new(primary!("alt-n"), NewPaper, None),
        KeyBinding::new(primary!("shift-n"), NewCollection, None),
        KeyBinding::new(primary!("alt-p"), ToggleNotePreview, None),
        // Outside text fields, where these keys edit text. ⌘I is Finder's
        // Get Info, and ⌘⌫ its Move to Trash.
        KeyBinding::new(primary!("i"), EditPaper, Some("!Input")),
        KeyBinding::new(
            if cfg!(target_os = "macos") {
                "cmd-backspace"
            } else {
                "delete"
            },
            DeletePaper,
            Some("!Input"),
        ),
    ];
    // F11 as in Windows and Linux readers. On macOS, AppKit's menu item
    // (see `view_menu`) has Globe-F, but ⌃⌘F, the shortcut Apple documents,
    // never reaches AppKit past GPUI's view.
    bindings.push(KeyBinding::new(
        if cfg!(target_os = "macos") {
            "ctrl-cmd-f"
        } else {
            "f11"
        },
        ToggleFullScreen,
        None,
    ));
    #[cfg(target_os = "macos")]
    bindings.push(workspace::quick_look::key_binding());
    bindings.extend(reader::key_bindings());
    bindings.extend(palette::key_bindings());
    bindings
}

#[cfg(test)]
mod tests {
    /// `KeyBinding::new` panics on a keystroke it cannot parse, which would
    /// stop the app at launch on that system.
    #[test]
    fn every_shortcut_parses() {
        assert!(super::key_bindings().len() > 10);
    }
}
