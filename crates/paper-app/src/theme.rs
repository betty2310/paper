//! The look of the app. The colors come from Eldir's themes in
//! `themes.json`; Settings picks one for Light Mode and one for Dark Mode,
//! and whether to follow the system. Each part of the window has its own
//! color of the theme: `sidebar` for the side panels, and `background` for
//! the content and the toolbar over it. On macOS the sidebar is translucent
//! over the window's blur (`sidebar_background`).
//! gpui-component's parts read `cx.theme()`; Paper's own views read
//! [`metrics`] for sizes and `cx.theme()` for colors, and never write a
//! literal color or size.

use std::rc::Rc;

use gpui_kit::component::{Theme, ThemeConfig, ThemeMode};
use gpui_kit::*;

/// Sizes of the layout.
pub mod metrics {
    use gpui_kit::{Pixels, Rems, px, rems};

    pub const WINDOW_WIDTH: Pixels = px(1180.);
    pub const WINDOW_HEIGHT: Pixels = px(760.);
    /// The side panels' widths until the user drags an edge, and the range
    /// a drag keeps them in. The sidebar's least width still fits its top
    /// row's buttons beside the traffic lights.
    pub const SIDEBAR_WIDTH: Pixels = px(220.);
    pub const SIDEBAR_MIN_WIDTH: Pixels = px(190.);
    pub const SIDEBAR_MAX_WIDTH: Pixels = px(400.);
    pub const INSPECTOR_WIDTH: Pixels = px(340.);
    pub const INSPECTOR_MIN_WIDTH: Pixels = px(280.);
    pub const INSPECTOR_MAX_WIDTH: Pixels = px(520.);
    /// A drag on a panel's edge stops before the content gets narrower.
    pub const CONTENT_MIN_WIDTH: Pixels = px(320.);
    /// The area over a panel's edge that starts a resize, wider than the
    /// one-pixel border so it is easy to hit.
    pub const PANEL_EDGE_HIT_WIDTH: Pixels = px(6.);
    /// The top row of each column: the traffic lights over the sidebar, the
    /// tabs over the content, and the panel button over the inspector.
    pub const TITLE_BAR_HEIGHT: Pixels = px(44.);
    /// A reader tab shrinks to its minimum before the tabs scroll.
    pub const TAB_MIN_WIDTH: Pixels = px(96.);
    pub const TAB_MAX_WIDTH: Pixels = px(220.);
    /// A tab's pill, and the toolbar controls beside the tabs.
    pub const TAB_HEIGHT: Pixels = px(28.);
    pub const TAB_RADIUS: Pixels = px(7.);
    /// The thin line between two tabs that are not in front.
    pub const TAB_SEPARATOR_HEIGHT: Pixels = px(14.);
    /// The Grid and List buttons of the view switch.
    pub const VIEW_BUTTON_WIDTH: Pixels = px(30.);
    pub const VIEW_BUTTON_HEIGHT: Pixels = px(22.);
    /// A row of the library's list view.
    pub const LIST_ROW_HEIGHT: Pixels = px(34.);
    pub const LIST_AUTHORS_WIDTH: Pixels = px(180.);
    pub const LIST_JOURNAL_WIDTH: Pixels = px(160.);
    pub const LIST_YEAR_WIDTH: Pixels = px(40.);
    /// Icons in the tabs and the sidebar.
    pub const ICON_SIZE: Pixels = px(14.);
    pub const SIDEBAR_ROW_HEIGHT: Pixels = px(28.);
    /// A paper dragged to a collection: its pill, below and to the right
    /// of the pointer.
    pub const DRAG_PILL_OFFSET: gpui_kit::Point<Pixels> = gpui_kit::Point {
        x: px(12.),
        y: px(10.),
    };
    pub const DRAG_PILL_MAX_WIDTH: Pixels = px(260.);
    /// From the edge of the sidebar's name field to its text: its padding
    /// and its one-pixel border.
    pub const NAME_FIELD_INSET: Pixels = px(6.);
    pub const PADDING: Pixels = px(16.);
    pub const GAP: Pixels = px(8.);
    /// The library's margin around the cards, and the space between them.
    pub const LIBRARY_PADDING: Pixels = px(32.);
    pub const CARD_GAP: f32 = 28.;
    pub const ROW_GAP: Pixels = px(36.);
    /// The figure well height a row starts from before it is justified.
    pub const CARD_TARGET_HEIGHT: f32 = 150.;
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
    /// The interface's text, set at the root of each window.
    pub const TEXT_SIZE: Pixels = px(13.);
    /// gpui-component sizes its menus, buttons, fields, and dialogs in rems,
    /// and draws them as designed, on whole pixels, at a 16 px rem: menus get
    /// 14 px text on 26 px rows. A 13 px rem drew them at 81%, with 11.4 px
    /// menu text. The rem is not the text size; see `TEXT_SIZE`.
    pub const REM_SIZE: Pixels = px(16.);
    /// Room for the traffic lights on macOS at the start of the top row.
    /// Elsewhere the window controls sit at the end of the last column.
    pub fn title_bar_start(window: &gpui_kit::Window) -> Pixels {
        if cfg!(target_os = "macos") && !window.is_fullscreen() {
            px(84.)
        } else {
            GAP
        }
    }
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
    pub const CAPTION_SIZE: Pixels = px(12.);
    pub const TOPICS_WIDTH: Pixels = px(480.);
    pub const TOPICS_LIST_HEIGHT: Pixels = px(320.);
    /// The reader: space beside and between pages.
    pub const PAGE_MARGIN: Pixels = px(24.);
    pub const PAGE_GAP: Pixels = px(12.);
    /// The reader's controls: a capsule floating over the pages, this far
    /// below the reader's top edge, and its buttons.
    pub const CONTROLS_INSET: Pixels = px(16.);
    pub const CONTROLS_HEIGHT: Pixels = px(36.);
    pub const CONTROLS_PADDING: Pixels = px(6.);
    /// As tall as gpui-component's small buttons, so the fields' wells and
    /// the buttons line up.
    pub const CONTROL_SIZE: Rems = rems(1.5);
    /// From the reader's top edge to the capsule's bottom edge: the first
    /// page starts a page gap under it, and jumps land under it.
    pub const CONTROLS_CLEARANCE: Pixels = px(52.);
    pub const PAGE_FIELD_WIDTH: Pixels = px(40.);
    pub const SEARCH_FIELD_WIDTH: Pixels = px(240.);
    /// The narrowest the search field gets when the reader is too narrow
    /// for all of it.
    pub const SEARCH_FIELD_MIN_WIDTH: Pixels = px(120.);
    /// The note in a PDF's sidebar: the same text size and line height to
    /// edit and rendered, so switching keeps the text in place.
    pub const NOTE_TEXT_SIZE: Pixels = px(13.);
    pub const NOTE_LINE_HEIGHT: Pixels = px(20.);
    /// gpui-component's large text field pads its text this much; the
    /// rendered note matches it.
    pub const NOTE_PADDING_X: Pixels = px(12.);
    pub const NOTE_PADDING_Y: Pixels = px(10.);
    pub const NOTE_RADIUS: Pixels = px(8.);
    /// Rendered headings by level, smaller than a page's for the sidebar.
    pub const NOTE_HEADING_SIZES: [f32; 3] = [17., 15., 13.];
    /// The command palette and the Add Paper by DOI popup: one panel with a
    /// large field at its top, as in Raycast's launcher. Both share the
    /// width, the field, and the place in the window, so switching between
    /// them keeps the field still.
    /// Raycast's launcher is 750 × 475 with a 56 px search bar. The palette
    /// keeps that size whatever it lists, so it never jumps; a small window
    /// gets a smaller panel (see `popup_height`).
    pub const POPUP_WIDTH: Pixels = px(750.);
    pub const POPUP_HEIGHT: Pixels = px(475.);
    pub const POPUP_RADIUS: Pixels = px(12.);
    pub const POPUP_FIELD_HEIGHT: Pixels = px(56.);
    pub const POPUP_FIELD_TEXT: Pixels = px(18.);
    /// Where the text of the field and of the body starts: the palette
    /// list's padding (a quarter rem) and its rows' (half a rem), so the
    /// field, the rows, and the DOI popup's card start at one edge.
    pub const POPUP_INSET: Rems = rems(0.75);
    /// Above and below the DOI popup's hint or card.
    pub const POPUP_BODY_PADDING: Pixels = px(12.);
    /// The text of a palette row, and the authors line under a paper.
    pub const PALETTE_ROW_TEXT: Pixels = px(15.);
    pub const PALETTE_ROW_DETAIL: Pixels = px(12.);
    /// Added above and below a row's content, over the list's own padding.
    pub const PALETTE_ROW_PADDING: Pixels = px(3.);
    /// The icons of the field and of the rows, and the gap to their text,
    /// so the text of the field and of the rows starts at one edge.
    pub const PALETTE_ICON: Pixels = px(18.);
    pub const PALETTE_ICON_GAP: Pixels = px(10.);
    /// A tag's color dot, in place of a command's icon.
    pub const PALETTE_TAG_DOT: Pixels = px(8.);
    /// The Edit Paper Details form: labels at the start of each row, right
    /// aligned, centered on the first line of a field.
    pub const EDIT_PAPER_WIDTH: Pixels = px(520.);
    pub const FORM_LABEL_WIDTH: Pixels = px(56.);
    /// How far a textarea's first line sits below a medium input's center.
    pub const TEXTAREA_LINE_OFFSET: Pixels = px(3.);
    pub const YEAR_FIELD_WIDTH: Pixels = px(88.);
    /// The question before a paper is deleted, and the name of a new
    /// collection or tag.
    pub const CONFIRM_WIDTH: Pixels = px(400.);
    pub const NAME_DIALOG_WIDTH: Pixels = px(360.);
    /// Between a DOI or citation and its card.
    pub const CARD_OFFSET: Pixels = px(6.);
    /// Reader zoom limits and step.
    pub const MIN_ZOOM: f32 = 0.5;
    pub const MAX_ZOOM: f32 = 4.;
    pub const ZOOM_STEP: f32 = 1.25;

    /// The palette's height in a window this tall: Raycast's, but never more
    /// than three fifths of the window, so a short window keeps space around
    /// the panel and its list scrolls sooner.
    pub fn popup_height(window_height: Pixels) -> Pixels {
        POPUP_HEIGHT.min(window_height * 0.6)
    }

    /// Where a popup's top edge sits in a window this tall: two fifths of
    /// the height the palette leaves free are above it, so the panel sits a
    /// little above the middle, as Raycast's does on a laptop's screen. The
    /// DOI popup is shorter but starts here too.
    pub fn popup_top(window_height: Pixels) -> Pixels {
        (window_height - popup_height(window_height)) * 0.4
    }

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

/// The colors a tag can take, by name. They are data, not part of a theme:
/// the library stores the `#RRGGBB` value, and these are the values the
/// Swift app stored, so a tag keeps its color in both apps.
pub const TAG_COLORS: [(&str, &str); 8] = [
    ("Red", "#D25F55"),
    ("Orange", "#DE8A3E"),
    ("Yellow", "#D9AE36"),
    ("Green", "#67A55A"),
    ("Teal", "#3E9A92"),
    ("Blue", "#4F87C9"),
    ("Purple", "#8C6CC6"),
    ("Pink", "#D3699A"),
];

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

/// The Settings window's background, under its grouped sections.
pub fn window_background(cx: &App) -> Hsla {
    cx.global::<Theme>().colors.background
}

/// How the library window's background is made. On macOS the window blurs
/// the desktop behind it, and the sidebar lets that blur show through. Other
/// systems blur unevenly or not at all, so there the theme paints solid
/// colors.
#[cfg(target_os = "macos")]
pub const LIBRARY_WINDOW_BACKGROUND: WindowBackgroundAppearance =
    WindowBackgroundAppearance::Blurred;
#[cfg(not(target_os = "macos"))]
pub const LIBRARY_WINDOW_BACKGROUND: WindowBackgroundAppearance =
    WindowBackgroundAppearance::Opaque;

/// Lets the window's blur show through the library window where it has one.
/// gpui-component's root paints the theme's background under every view of
/// the window, so nothing behind the window shows. The library's columns
/// paint their own colors, so its root paints nothing. Call it once the
/// window is open: before that the window has no root.
pub fn show_window_blur(window: &mut Window, cx: &mut App) {
    if LIBRARY_WINDOW_BACKGROUND != WindowBackgroundAppearance::Blurred {
        return;
    }
    gpui_kit::base::Root::update(window, cx, |root, _, _| {
        root.style().background = Some(transparent_black().into());
    });
}

/// How much of the theme's sidebar color covers the window's blur. Nearly
/// all of it, as in a native macOS sidebar: the wallpaper only tints the
/// sidebar, and the text reads the same over any wallpaper.
const SIDEBAR_OPACITY: f32 = 0.9;

/// The sidebar's color: the theme's, a little translucent where the window
/// blurs the desktop, so the wallpaper tints it softly.
pub fn sidebar_background(cx: &App) -> Hsla {
    let sidebar = cx.global::<Theme>().colors.sidebar;
    if LIBRARY_WINDOW_BACKGROUND == WindowBackgroundAppearance::Blurred {
        sidebar.opacity(SIDEBAR_OPACITY)
    } else {
        sidebar
    }
}

/// A surface that sits above the content, such as the tab in front or the
/// picked button of a switch: lighter than the content in both modes, in
/// the content's own hue.
pub fn raised(cx: &App) -> Hsla {
    let theme = cx.global::<Theme>();
    let mut color = theme.colors.background;
    color.l = if theme.mode.is_dark() {
        (color.l + 0.07).min(1.)
    } else {
        color.l + (1. - color.l) * 0.75
    };
    color
}

/// The color themes Settings picked, saved in `settings.json`.
#[derive(Clone, Default, PartialEq)]
pub struct ThemeChoice {
    /// `Some(true)` keeps Dark Mode and `Some(false)` Light Mode; `None`
    /// follows the system.
    pub dark: Option<bool>,
    /// The themes of each mode by name; `None`, or a name `themes.json`
    /// does not have, gives the mode's first theme.
    pub light_theme: Option<String>,
    pub dark_theme: Option<String>,
}

impl Global for ThemeChoice {}

impl ThemeChoice {
    /// Reads the saved mode: `light`, `dark`, or anything else for System.
    pub fn new(
        mode: Option<&str>,
        light_theme: Option<String>,
        dark_theme: Option<String>,
    ) -> Self {
        Self {
            dark: match mode {
                Some("dark") => Some(true),
                Some("light") => Some(false),
                _ => None,
            },
            light_theme,
            dark_theme,
        }
    }
}

/// Every theme of `themes.json`, in its order. Each mode's first theme is
/// its default: Misty Forest and Orchard Breeze, Eldir's defaults.
struct Themes(Vec<Rc<ThemeConfig>>);

impl Global for Themes {}

impl Themes {
    fn load() -> Self {
        let file: serde_json::Value =
            serde_json::from_str(include_str!("themes.json")).expect("themes.json is JSON");
        let themes = file["themes"].as_array().expect("themes.json lists themes");
        Self(
            themes
                .iter()
                .map(|theme| {
                    Rc::new(
                        serde_json::from_value(theme.clone())
                            .expect("themes.json holds theme configs"),
                    )
                })
                .collect(),
        )
    }

    fn of_mode(&self, mode: ThemeMode) -> impl Iterator<Item = &Rc<ThemeConfig>> {
        self.0.iter().filter(move |theme| theme.mode == mode)
    }

    fn find(&self, name: Option<&str>, mode: ThemeMode) -> Rc<ThemeConfig> {
        self.of_mode(mode)
            .find(|theme| Some(theme.name.as_ref()) == name)
            .or_else(|| self.of_mode(mode).next())
            .expect("themes.json has a light and a dark theme")
            .clone()
    }
}

/// The names of the Dark Mode themes, or of the Light Mode ones.
pub fn theme_names(dark: bool, cx: &mut App) -> Vec<SharedString> {
    let mode = if dark {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    themes(cx)
        .of_mode(mode)
        .map(|theme| theme.name.clone())
        .collect()
}

fn themes(cx: &mut App) -> &Themes {
    if !cx.has_global::<Themes>() {
        cx.set_global(Themes::load());
    }
    cx.global::<Themes>()
}

/// Shows `choice` from now on, in every window.
pub fn set_theme_choice(choice: ThemeChoice, cx: &mut App) {
    cx.set_global(choice);
    apply(cx);
    cx.refresh_windows();
}

/// Applies the chosen theme now, and again whenever the system switches
/// between Light and Dark Mode.
pub fn follow_system(window: &mut Window, cx: &mut App) {
    load_system_serif(cx);
    cx.set_global(SystemDark(is_dark(window.appearance())));
    apply(cx);
    window
        .observe_window_appearance(|window, cx| {
            cx.set_global(SystemDark(is_dark(window.appearance())));
            apply(cx);
        })
        .detach();
    // Code that switches gpui-component's theme mode directly, such as
    // gpui-kit's driver, acts as the system would.
    cx.observe_global::<Theme>(|cx| {
        let dark = cx.global::<Theme>().mode.is_dark();
        if cx.try_global::<Applied>().map(|applied| applied.0) != Some(dark) {
            cx.set_global(SystemDark(dark));
            apply(cx);
        }
    })
    .detach();
}

/// Whether the system shows Dark Mode.
struct SystemDark(bool);
impl Global for SystemDark {}

/// Whether the mode applied last is Dark Mode.
struct Applied(bool);
impl Global for Applied {}

fn is_dark(appearance: WindowAppearance) -> bool {
    matches!(
        appearance,
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    )
}

fn apply(cx: &mut App) {
    let choice = cx.try_global::<ThemeChoice>().cloned().unwrap_or_default();
    let system = cx.try_global::<SystemDark>().is_some_and(|system| system.0);
    let dark = choice.dark.unwrap_or(system);
    let themes = themes(cx);
    let light = themes.find(choice.light_theme.as_deref(), ThemeMode::Light);
    let dark_theme = themes.find(choice.dark_theme.as_deref(), ThemeMode::Dark);
    cx.set_global(Applied(dark));
    // `Theme::change` loads the colors of the mode's config again, also when
    // the mode stays the same.
    Theme::update(cx, |theme| {
        theme.light_theme = light;
        theme.dark_theme = dark_theme;
    });
    Theme::change(
        if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        None,
        cx,
    );
    let family = interface_font(cx);
    Theme::update(cx, |theme| {
        theme.font_family = family;
        theme.font_size = metrics::REM_SIZE;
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
