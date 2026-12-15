//! The look of the app. On macOS the theme follows the system: the accent
//! color the user picked in System Settings, Light or Dark Mode, and the
//! system fonts. gpui-component's parts read `cx.theme()`; Paper's own views
//! read [`metrics`] for sizes and `cx.theme()` for colors, and never write a
//! literal color or size.

use gpui_kit::component::{Theme, ThemeMode};
use gpui_kit::*;

/// Sizes of the layout.
pub mod metrics {
    use gpui_kit::{Pixels, px};

    pub const WINDOW_WIDTH: Pixels = px(1180.);
    pub const WINDOW_HEIGHT: Pixels = px(760.);
    pub const SIDEBAR_WIDTH: Pixels = px(220.);
    pub const INSPECTOR_WIDTH: Pixels = px(340.);
    /// The top row of each column: the traffic lights over the sidebar, the
    /// tabs over the content, and the panel button over the inspector.
    pub const TITLE_BAR_HEIGHT: Pixels = px(40.);
    /// A reader tab shrinks to its minimum before the tabs scroll.
    pub const TAB_MIN_WIDTH: Pixels = px(96.);
    pub const TAB_MAX_WIDTH: Pixels = px(220.);
    /// Icons in the tabs and the sidebar.
    pub const ICON_SIZE: Pixels = px(14.);
    pub const SIDEBAR_ROW_HEIGHT: Pixels = px(28.);
    pub const PADDING: Pixels = px(16.);
    pub const GAP: Pixels = px(8.);
    pub const CARD_GAP: f32 = 12.;
    pub const ROW_GAP: Pixels = px(16.);
    /// The figure well height a row starts from before it is justified.
    pub const CARD_TARGET_HEIGHT: f32 = 140.;
    pub const CARD_RADIUS: Pixels = px(10.);
    /// The label column of the inspector's Details section.
    pub const DETAIL_LABEL_WIDTH: Pixels = px(88.);
    /// Between a selected card's well and its selection ring.
    pub const RING_GAP: Pixels = px(3.);
    /// Between a card's well and its picture.
    pub const CARD_INSET: Pixels = px(4.);
    /// The serif for paper titles. macOS hides its system serif behind a
    /// dot, as it does `.SystemUIFont`. Windows ships Georgia, and nearly
    /// every Linux desktop ships DejaVu.
    #[cfg(target_os = "macos")]
    pub const TITLE_FONT: &str = ".New York";
    #[cfg(target_os = "windows")]
    pub const TITLE_FONT: &str = "Georgia";
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    pub const TITLE_FONT: &str = "DejaVu Serif";
    /// GPUI resolves this to each system's interface font.
    pub const INTERFACE_FONT: &str = ".SystemUIFont";
    /// Room for the traffic lights on macOS at the start of the top row.
    /// Elsewhere the window controls sit at the end of the last column.
    #[cfg(target_os = "macos")]
    pub const TITLE_BAR_START: Pixels = px(84.);
    #[cfg(not(target_os = "macos"))]
    pub const TITLE_BAR_START: Pixels = px(8.);
    /// The Settings window.
    pub const SETTINGS_WIDTH: Pixels = px(520.);
    pub const SETTINGS_HEIGHT: Pixels = px(520.);
    pub const SETTINGS_MIN_WIDTH: Pixels = px(420.);
    pub const SETTINGS_MIN_HEIGHT: Pixels = px(280.);
    /// The traffic lights' row and the row of pane buttons under it.
    pub const SETTINGS_TITLE_HEIGHT: Pixels = px(28.);
    pub const SETTINGS_TOOLBAR_HEIGHT: Pixels = px(56.);
    pub const PANE_BUTTON_WIDTH: Pixels = px(72.);
    /// A grouped form: its sections, rows, and the field beside a label.
    pub const SECTION_RADIUS: Pixels = px(8.);
    pub const SECTION_GAP: Pixels = px(20.);
    pub const ROW_HEIGHT: Pixels = px(40.);
    pub const FIELD_WIDTH: Pixels = px(240.);
    pub const CAPTION_SIZE: Pixels = px(11.);
    pub const TOPICS_WIDTH: Pixels = px(480.);
    pub const TOPICS_LIST_HEIGHT: Pixels = px(320.);
    /// The reader: space beside and between pages, and the floating capsule.
    pub const PAGE_MARGIN: Pixels = px(24.);
    pub const PAGE_GAP: Pixels = px(12.);
    pub const CAPSULE_HEIGHT: Pixels = px(36.);
    pub const CAPSULE_INSET: Pixels = px(16.);
    /// The command palette: a panel near the top of the window, as in Zed.
    pub const PALETTE_WIDTH: Pixels = px(600.);
    pub const PALETTE_TOP: Pixels = px(64.);
    pub const PALETTE_LIST_HEIGHT: Pixels = px(380.);
    pub const PALETTE_RADIUS: Pixels = px(12.);
    /// Between a palette row's icon and its text.
    pub const PALETTE_ICON_GAP: Pixels = px(10.);
    /// A tag's color dot, in place of a command's icon.
    pub const PALETTE_TAG_DOT: Pixels = px(8.);
    /// Between a DOI or citation and its card.
    pub const CARD_OFFSET: Pixels = px(6.);
    /// Reader zoom limits and step.
    pub const MIN_ZOOM: f32 = 0.5;
    pub const MAX_ZOOM: f32 = 4.;
    pub const ZOOM_STEP: f32 = 1.25;

    /// The width of the content in a window this wide. The open panels and
    /// the borders beside the content take the rest.
    pub fn center_width(window_width: Pixels, cx: &gpui_kit::App) -> f32 {
        let chrome = cx
            .try_global::<super::Chrome>()
            .copied()
            .unwrap_or_default();
        f32::from(window_width - chrome.width).max(100.)
    }
}

/// The width the window gives to everything beside the content: the open
/// panels and their borders. The workspace sets it when a panel opens or
/// closes; the reader reads it for fit-width.
#[derive(Clone, Copy, PartialEq)]
pub struct Chrome {
    pub width: Pixels,
}

impl Default for Chrome {
    fn default() -> Self {
        Self {
            width: metrics::SIDEBAR_WIDTH + metrics::INSPECTOR_WIDTH + px(2.),
        }
    }
}

impl Global for Chrome {}

/// The font families the user picked in Settings, `None` for the system's.
#[derive(Default, Clone, PartialEq)]
pub struct Fonts {
    pub title: Option<String>,
    pub interface: Option<String>,
}

impl Global for Fonts {}

/// The family for paper titles.
pub fn title_font(cx: &App) -> SharedString {
    cx.try_global::<Fonts>()
        .and_then(|fonts| fonts.title.clone())
        .map_or(metrics::TITLE_FONT.into(), SharedString::from)
}

fn interface_font(cx: &App) -> SharedString {
    cx.try_global::<Fonts>()
        .and_then(|fonts| fonts.interface.clone())
        .map_or(metrics::INTERFACE_FONT.into(), SharedString::from)
}

/// Uses `fonts` from now on, in every window.
pub fn set_fonts(fonts: Fonts, cx: &mut App) {
    cx.set_global(fonts);
    let family = interface_font(cx);
    Theme::update(cx, |theme| theme.font_family = family);
    cx.refresh_windows();
}

/// The Settings window's background, under its grouped sections: AppKit's
/// window background color.
pub fn window_background(cx: &App) -> Hsla {
    if cx.global::<Theme>().mode.is_dark() {
        gray(0.196, 1.)
    } else {
        gray(0.925, 1.)
    }
}

/// Applies the system theme now, and again whenever the window's appearance
/// changes (Light, Dark, or a new accent color).
pub fn follow_system(window: &mut Window, cx: &mut App) {
    load_system_serif(cx);
    apply(is_dark(window.appearance()), cx);
    window
        .observe_window_appearance(|window, cx| apply(is_dark(window.appearance()), cx))
        .detach();
    // Code that switches gpui-component's theme mode directly, such as
    // gpui-kit's driver, gets its stock colors. Put the system colors back.
    cx.observe_global::<Theme>(|cx| {
        let dark = cx.global::<Theme>().mode.is_dark();
        if cx.try_global::<Applied>().map(|applied| applied.0) != Some(dark) {
            apply(dark, cx);
        }
    })
    .detach();
}

/// The mode the system colors were last applied for.
struct Applied(bool);
impl Global for Applied {}

fn is_dark(appearance: WindowAppearance) -> bool {
    matches!(
        appearance,
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

fn apply(dark: bool, cx: &mut App) {
    cx.set_global(Applied(dark));
    Theme::change(
        if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        None,
        cx,
    );
    let accent = system_accent();
    let family = interface_font(cx);
    Theme::update(cx, |theme| {
        theme.font_family = family;
        theme.font_size = px(13.);
        // AppKit's dynamic colors at their documented values. The window
        // background shows the blur, so the chrome is clear.
        let label = if dark { gray(1., 0.85) } else { gray(0., 0.85) };
        let secondary = if dark { gray(1., 0.55) } else { gray(0., 0.5) };
        let separator = if dark { gray(1., 0.1) } else { gray(0., 0.1) };
        let content = if dark { gray(0.12, 1.) } else { gray(1., 1.) };
        let fill = if dark { gray(1., 0.06) } else { gray(0., 0.05) };
        let colors = &mut theme.colors;
        colors.foreground = label;
        colors.muted_foreground = secondary;
        colors.border = separator;
        colors.background = content;
        colors.muted = fill;
        colors.title_bar = transparent_black();
        colors.title_bar_border = separator;
        colors.sidebar = transparent_black();
        colors.sidebar_foreground = label;
        colors.sidebar_border = separator;
        colors.sidebar_accent = accent.opacity(0.16);
        colors.sidebar_accent_foreground = accent;
        colors.primary = accent;
        colors.ring = accent;
        colors.link = accent;
        colors.selection = accent.opacity(0.22);
        colors.accent = fill;
        colors.list_hover = fill;
        colors.list_active = accent.opacity(0.12);
        colors.list_active_border = accent;
        // A grouped form's section, over `window_background`.
        colors.group_box = if dark { gray(1., 0.05) } else { gray(1., 0.6) };
    });
}

/// GPUI lists only the fonts a user can pick, so macOS's hidden system serif
/// (New York, `.New York`) must be loaded from its file. Without it, titles
/// fall back to the system sans.
fn load_system_serif(cx: &mut App) {
    const NEW_YORK: &str = "/System/Library/Fonts/NewYork.ttf";
    if !cfg!(target_os = "macos") {
        return;
    }
    match std::fs::read(NEW_YORK) {
        Ok(bytes) => {
            if let Err(error) = cx.text_system().add_fonts(vec![bytes.into()]) {
                eprintln!("paper-app: cannot load {NEW_YORK}: {error}");
            }
        }
        Err(error) => eprintln!("paper-app: cannot read {NEW_YORK}: {error}"),
    }
}

fn gray(lightness: f32, alpha: f32) -> Hsla {
    hsla(0., 0., lightness, alpha)
}

/// The accent color from System Settings > Appearance.
#[cfg(target_os = "macos")]
fn system_accent() -> Hsla {
    use objc2_app_kit::{NSColor, NSColorSpace};
    #[allow(unused_unsafe)]
    unsafe {
        let color = NSColor::controlAccentColor();
        match color.colorUsingColorSpace(&NSColorSpace::sRGBColorSpace()) {
            Some(srgb) => Rgba {
                r: srgb.redComponent() as f32,
                g: srgb.greenComponent() as f32,
                b: srgb.blueComponent() as f32,
                a: 1.,
            }
            .into(),
            None => default_accent(),
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn system_accent() -> Hsla {
    default_accent()
}

/// macOS's default blue.
fn default_accent() -> Hsla {
    rgb(0x007aff).into()
}
