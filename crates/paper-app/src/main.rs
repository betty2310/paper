//! Paper's desktop app in GPUI: the library and the PDF reader.
//!
//! Usage: paper-app <library dir> [--capture <png>] [--bench <seconds> [--out <json>]]
//!
//! `--bench` needs the `bench` feature and `--capture` the `capture` feature.
//!
//! PDFium is a shared library beside the app. The app looks for it in
//! `PAPER_PDFIUM_DIR`, then next to the executable, then in the app bundle's
//! `Frameworks` folder. Without it, the library works and reader tabs say
//! that PDFium is missing.

#[cfg(feature = "bench")]
mod bench;
mod cards;
mod events;
mod icons;
mod inspector;
mod markup;
mod previews;
mod reader;
mod settings;
mod theme;
mod workspace;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use gpui_kit::component::TitleBar;
use gpui_kit::*;
use paper_engine::Engine;
use paper_pdf::Pdf;

actions!(
    paper,
    [
        Quit,
        CloseTab,
        OpenSelected,
        Find,
        NextTab,
        PreviousTab,
        ZoomIn,
        ZoomOut,
        FitWidth,
        CopySelection,
        HighlightSelection,
        OpenSettings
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
}

const USAGE: &str =
    "usage: paper-app <library dir> [--capture <png>] [--bench <seconds> [--out <json>]]";

fn main() {
    let started = Instant::now();
    let mut args = std::env::args().skip(1);
    let Some(library) = args.next().map(PathBuf::from) else {
        eprintln!("{USAGE}");
        std::process::exit(2);
    };
    let mut launch = Launch {
        capture: None,
        #[cfg(feature = "bench")]
        bench: None,
        started,
    };
    while let Some(flag) = args.next() {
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
    let engine = match Engine::open_library(&library) {
        Ok(engine) => Arc::new(engine),
        Err(error) => {
            eprintln!("paper-app: cannot open {}: {error}", library.display());
            std::process::exit(1);
        }
    };
    let pdf = start_pdfium();

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            init_menus(cx);
            let saved = engine.settings();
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
            let bounds = Bounds::centered(
                None,
                size(theme::metrics::WINDOW_WIDTH, theme::metrics::WINDOW_HEIGHT),
                cx,
            );
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Paper".into()),
                        appears_transparent: true,
                        // Centered in the 52 px title bar, as in the Swift app.
                        traffic_light_position: Some(point(px(18.), px(18.))),
                    }),
                    // macOS draws an NSVisualEffectView behind the whole window.
                    window_background: WindowBackgroundAppearance::Blurred,
                    window_min_size: Some(size(px(760.), px(440.))),
                    ..TitleBar::window_options()
                },
                cx,
                move |window, cx| {
                    theme::follow_system(window, cx);
                    cx.new(|cx| workspace::Workspace::new(engine, pdf, launch, window, cx))
                },
            )
            .detach_and_log_err(cx);
        });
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

/// The app menu. macOS shows it in its menu bar as a real NSMenu, with the
/// shortcuts next to the items.
fn init_menus(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-,", OpenSettings, None),
        KeyBinding::new("cmd-w", CloseTab, None),
        KeyBinding::new("enter", OpenSelected, None),
        KeyBinding::new("cmd-f", Find, None),
        KeyBinding::new("cmd-}", NextTab, None),
        KeyBinding::new("cmd-{", PreviousTab, None),
        KeyBinding::new("ctrl-tab", NextTab, None),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, None),
        KeyBinding::new("cmd-=", ZoomIn, None),
        KeyBinding::new("cmd-+", ZoomIn, None),
        KeyBinding::new("cmd--", ZoomOut, None),
        KeyBinding::new("cmd-0", FitWidth, None),
        KeyBinding::new("cmd-c", CopySelection, None),
        KeyBinding::new("cmd-shift-h", HighlightSelection, None),
    ]);
    cx.set_menus([
        Menu::new("Paper").items([
            MenuItem::action("Settings…", OpenSettings),
            MenuItem::separator(),
            MenuItem::action("Quit Paper", Quit),
        ]),
        Menu::new("File").items([
            MenuItem::action("Open", OpenSelected),
            MenuItem::separator(),
            MenuItem::action("Close Tab", CloseTab),
        ]),
        Menu::new("Edit").items([
            MenuItem::action("Copy", CopySelection),
            MenuItem::separator(),
            MenuItem::action("Highlight Selection", HighlightSelection),
            MenuItem::separator(),
            MenuItem::action("Find", Find),
        ]),
        Menu::new("View").items([
            MenuItem::action("Zoom In", ZoomIn),
            MenuItem::action("Zoom Out", ZoomOut),
            MenuItem::action("Fit Width", FitWidth),
        ]),
        Menu::new("Window").items([
            MenuItem::action("Show Next Tab", NextTab),
            MenuItem::action("Show Previous Tab", PreviousTab),
        ]),
    ]);
}
