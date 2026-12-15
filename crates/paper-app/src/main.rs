//! Paper's desktop app in GPUI. Phase 0 spike: the library window over a real
//! library, to compare with the shipped Swift app.
//!
//! Usage: paper-app <library dir> [--capture <png>]

mod cards;
mod events;
mod theme;
mod workspace;

use std::path::PathBuf;
use std::sync::Arc;

use gpui_kit::component::TitleBar;
use gpui_kit::*;
use paper_engine::Engine;

actions!(paper, [Quit]);

fn main() {
    let mut args = std::env::args().skip(1);
    let Some(library) = args.next().map(PathBuf::from) else {
        eprintln!("usage: paper-app <library dir> [--capture <png>]");
        std::process::exit(2);
    };
    let capture = match (args.next().as_deref(), args.next()) {
        (Some("--capture"), Some(path)) => Some(PathBuf::from(path)),
        (None, _) => None,
        _ => {
            eprintln!("usage: paper-app <library dir> [--capture <png>]");
            std::process::exit(2);
        }
    };
    let engine = match Engine::open_library(&library) {
        Ok(engine) => Arc::new(engine),
        Err(error) => {
            eprintln!("paper-app: cannot open {}: {error}", library.display());
            std::process::exit(1);
        }
    };

    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            init_menus(cx);
            cx.on_window_closed(|cx, _| cx.quit()).detach();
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
                    cx.new(|cx| workspace::Workspace::new(engine, capture, window, cx))
                },
            )
            .detach_and_log_err(cx);
        });
}

/// The app menu. macOS shows it in its menu bar as a real NSMenu.
fn init_menus(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
    cx.set_menus([
        Menu::new("Paper").items([MenuItem::action("Quit Paper", Quit)]),
        Menu::new("File").items([MenuItem::action("Close Window", Quit)]),
    ]);
}
