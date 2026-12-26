//! The look of the app. The colors come from Eldir's themes in
//! `themes.json`; Settings picks one for Light Mode and one for Dark Mode,
//! and whether to follow the system. Each part of the window has its own
//! color of the theme: `sidebar` for the side panels, and `background` for
//! the content and the toolbar over it. On macOS the sidebar is translucent
//! over the window's blur (`sidebar_background`).
//! gpui-component's parts read `cx.theme()`; Paper's own views read
//! [`metrics`] for sizes and `cx.theme()` for colors, and never write a
//! literal color or size.

use std::borrow::Cow;
use std::rc::Rc;

use gpui_kit::component::{Theme, ThemeConfig, ThemeMode};
use gpui_kit::*;

use crate::inspector::parse_hex;

/// The text steps of `docs/UI.md`. Each sets the size with its line height,
/// so a font picked in Settings cannot change the height of a row.
pub trait TypeScale: Styled {
    /// Section headers and the small names over or under something.
    fn text_label(self) -> Self {
        self.text_size(px(11.))
            .line_height(metrics::SMALL_LINE)
            .font_weight(FontWeight::MEDIUM)
    }

    /// Metadata, counts, captions, and hints.
    fn text_small(self) -> Self {
        self.text_size(px(12.)).line_height(metrics::SMALL_LINE)
    }

    /// Rows, tabs, controls, and paper titles in lists.
    fn text_body(self) -> Self {
        self.text_size(metrics::TEXT_SIZE)
            .line_height(metrics::BODY_LINE)
    }

    /// Body text that runs over several lines, such as an abstract.
    fn text_prose(self) -> Self {
        self.text_size(metrics::TEXT_SIZE).line_height(px(20.))
    }

    /// The main line of a floating panel.
    fn text_title(self) -> Self {
        self.text_size(px(15.)).line_height(px(20.))
    }

    /// The inspector's paper title.
    fn text_heading(self) -> Self {
        self.text_size(px(17.)).line_height(px(22.))
    }

    /// The largest text: the title font's sample in Settings and the page
    /// number of a presentation.
    fn text_display(self) -> Self {
        self.text_size(px(20.)).line_height(px(26.))
    }
}

impl<T: Styled> TypeScale for T {}

/// The one header over a group of rows or a section, in the case it is
/// written in.
pub fn section_header(label: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_label()
        .text_color(cx.global::<Theme>().colors.muted_foreground)
        .child(label.into())
}

/// Sizes of the layout.
pub mod metrics {
    use gpui_kit::{Pixels, Rems, Size, px, rems};

    /// The spacing steps. Every margin, padding, and gap is one of these,
    /// or `LIBRARY_PADDING` and the card gaps for the library's own air.
    pub const HAIR: Pixels = px(2.);
    pub const TIGHT: Pixels = px(4.);
    /// Between the sidebar's tag chips, and above and below the lines of a row
    /// that holds several.
    pub const SNUG: Pixels = px(6.);
    pub const GAP: Pixels = px(8.);
    /// Inside a card, and the end of a row from the pane's edge.
    pub const INSET: Pixels = px(12.);
    /// From a pane's edge to its text, and between its sections.
    pub const PADDING: Pixels = px(16.);
    /// The corners of rows, tabs, and controls. gpui-component's controls
    /// and menu rows use it too.
    pub const RADIUS: Pixels = px(6.);

    /// One line of label or small text, and of body text, for the views that
    /// reserve the height of a line or place something beside it.
    pub const SMALL_LINE: Pixels = px(16.);
    pub const BODY_LINE: Pixels = px(18.);
    /// A tag's chip, as tall as gpui-component's small controls.
    pub const CHIP_HEIGHT: Pixels = px(22.);
    /// A thin bar that marks something: an annotation's color, how far a
    /// paper is read, and the line a link landed on.
    pub const MARK_WIDTH: Pixels = px(3.);

    pub const WINDOW_WIDTH: Pixels = px(1180.);
    pub const WINDOW_HEIGHT: Pixels = px(760.);
    pub const WINDOW_MIN_SIZE: Size<Pixels> = Size {
        width: px(760.),
        height: px(440.),
    };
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
    /// A reader tab is as wide as its title, up to its maximum, and shrinks
    /// to its minimum before the tabs scroll.
    pub const TAB_MIN_WIDTH: Pixels = px(96.);
    pub const TAB_MAX_WIDTH: Pixels = px(320.);
    /// A pane of a split. Its controls and its search field still fit.
    pub const PANE_MIN_WIDTH: Pixels = px(240.);
    /// The split menu lists the titles of the open PDFs.
    pub const SPLIT_MENU_MAX_WIDTH: Pixels = px(320.);
    /// A tab's pill, and the toolbar controls beside the tabs.
    pub const TAB_HEIGHT: Pixels = px(28.);
    /// The thin line between two tabs that are not in front, and between the
    /// groups of the reader's controls.
    pub const SEPARATOR_HEIGHT: Pixels = px(16.);
    /// The Grid and List buttons of the view switch.
    pub const VIEW_BUTTON_WIDTH: Pixels = px(30.);
    pub const VIEW_BUTTON_HEIGHT: Pixels = px(22.);
    /// A row of the library's list view.
    pub const LIST_ROW_HEIGHT: Pixels = px(32.);
    pub const LIST_AUTHORS_WIDTH: Pixels = px(180.);
    pub const LIST_JOURNAL_WIDTH: Pixels = px(160.);
    pub const LIST_YEAR_WIDTH: Pixels = px(40.);
    /// Icons beside body text: rows, tabs, and menus. An even size, so it
    /// sits in the exact middle of their even heights.
    pub const ICON_SIZE: Pixels = px(14.);
    /// Icons beside small text.
    pub const ICON_SMALL: Pixels = px(12.);
    pub const SIDEBAR_ROW_HEIGHT: Pixels = px(28.);
    /// From the sidebar's edge to the tags' chips. A chip's round end looks
    /// further in than it is, so it starts a little before the header.
    pub const TAGS_INSET: Pixels = px(14.);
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
    /// The library's margin around the cards, and the space between them.
    pub const LIBRARY_PADDING: Pixels = px(32.);
    pub const CARD_GAP: f32 = 40.;
    pub const ROW_GAP: Pixels = px(40.);
    /// A card's sheet of paper: the least width it has in the grid, and the
    /// most, which the one card of a narrow window stops at.
    pub const SHEET_MIN_WIDTH: f32 = 184.;
    pub const SHEET_MAX_WIDTH: f32 = 280.;
    /// Cards and panels.
    pub const CARD_RADIUS: Pixels = px(8.);
    /// The label column of the inspector's Details section.
    pub const DETAIL_LABEL_WIDTH: Pixels = px(88.);
    /// Between the current page's thumbnail and its ring.
    pub const RING_GAP: Pixels = px(3.);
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
    /// with their text at 0.875 rem. This rem makes that text `TEXT_SIZE`,
    /// so it is the size of Paper's own text beside it. Menu rows are 24 px
    /// with 2 px between them, small controls 22 px, and dialog controls
    /// 30 px. GPUI rounds each length to whole device pixels.
    pub const REM_SIZE: Pixels = px(REM);
    const REM: f32 = 13. / 0.875;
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
    pub const PANE_ICON: Pixels = px(20.);
    /// A grouped form: its rows, and the field beside a label.
    pub const ROW_HEIGHT: Pixels = px(36.);
    pub const FIELD_WIDTH: Pixels = px(240.);
    pub const TOPICS_WIDTH: Pixels = px(480.);
    pub const TOPICS_LIST_HEIGHT: Pixels = px(320.);
    /// The reader: space beside and between pages.
    pub const PAGE_MARGIN: Pixels = px(24.);
    pub const PAGE_GAP: Pixels = px(12.);
    /// The reader's controls: a capsule floating over the pages, this far
    /// below the reader's top edge, and its buttons.
    pub const CONTROLS_INSET: Pixels = px(16.);
    pub const CONTROLS_HEIGHT: Pixels = px(34.);
    pub const CONTROLS_PADDING: Pixels = px(6.);
    /// As tall as gpui-component's small buttons, so the fields' wells and
    /// the buttons line up.
    pub const CONTROL_SIZE: Rems = rems(1.5);
    /// From the reader's top edge to the capsule's bottom edge: the first
    /// page starts a page gap under it, and jumps land under it.
    pub const CONTROLS_CLEARANCE: Pixels = px(50.);
    pub const PAGE_FIELD_WIDTH: Pixels = px(40.);
    pub const SEARCH_FIELD_WIDTH: Pixels = px(240.);
    /// The narrowest the search field gets when the reader is too narrow
    /// for all of it.
    pub const SEARCH_FIELD_MIN_WIDTH: Pixels = px(120.);
    /// gpui-component's large text field pads its text this much; the
    /// rendered note matches it.
    pub const NOTE_PADDING_X: Pixels = INSET;
    pub const NOTE_PADDING_Y: Pixels = px(10.);
    /// Rendered headings by level, smaller than a page's for the sidebar.
    pub const NOTE_HEADING_SIZES: [f32; 3] = [17., 15., 13.];
    /// The command palette and the Add Paper by DOI popup: one panel with a
    /// large field at its top, as in Raycast's launcher. Both share the
    /// width, the field, and the place in the window, so switching between
    /// them keeps the field still.
    /// The palette keeps one size whatever it lists, so it never jumps; a
    /// small window gets a smaller panel (see `popup_height`).
    pub const POPUP_WIDTH: Pixels = px(680.);
    pub const POPUP_HEIGHT: Pixels = px(440.);
    pub const POPUP_RADIUS: Pixels = px(12.);
    pub const POPUP_FIELD_HEIGHT: Pixels = px(48.);
    /// Where the text of the field and of the body starts: the palette
    /// list's padding (a quarter rem) and its rows' (half a rem), so the
    /// field, the rows, and the DOI popup's card start at one edge.
    pub const POPUP_INSET: Rems = rems(0.75);
    /// The lines of a palette row: a command's, and a paper's title over its
    /// authors. With the padding they make rows of 36 and 52 px.
    pub const PALETTE_COMMAND_LINES: Pixels = px(20.);
    pub const PALETTE_PAPER_LINES: Pixels = px(36.);
    /// Added above and below a row's lines, over the 0.375 rem of
    /// `Command`'s own rows, for 8 px.
    pub const PALETTE_ROW_PADDING: Pixels = px(8. - 0.375 * REM);
    /// The icons of the field and of the rows.
    pub const PALETTE_ICON: Pixels = px(16.);
    /// A tag's color dot, in place of an icon.
    pub const TAG_DOT: Pixels = px(8.);
    /// The Edit Paper Details form: labels at the start of each row, right
    /// aligned, centered on the first line of a field.
    pub const EDIT_PAPER_WIDTH: Pixels = px(520.);
    pub const FORM_LABEL_WIDTH: Pixels = px(56.);
    /// How far a textarea's first line sits below a medium input's center.
    pub const TEXTAREA_LINE_OFFSET: Pixels = px(10. - 0.375 * REM);
    pub const YEAR_FIELD_WIDTH: Pixels = px(88.);
    /// The question before a paper is deleted, and the name of a new
    /// collection or tag.
    pub const CONFIRM_WIDTH: Pixels = px(400.);
    pub const NAME_DIALOG_WIDTH: Pixels = px(360.);
    /// A pinned box over the pages. A drag within `PIN_CORNER / 2` of a
    /// corner resizes it. Its buttons sit clear of that.
    pub const PIN_BORDER: Pixels = px(1.);
    pub const PIN_MIN_WIDTH: Pixels = px(48.);
    pub const PIN_TOOLS_INSET: Pixels = px(6.);
    pub const PIN_CORNER: Pixels = px(16.);
    /// The area at a text box's right edge that a drag widens it with.
    pub const TEXT_EDGE: Pixels = px(10.);
    /// Between a DOI or citation and its card.
    pub const CARD_OFFSET: Pixels = px(6.);
    /// Reader zoom limits and step.
    pub const MIN_ZOOM: f32 = 0.5;
    pub const MAX_ZOOM: f32 = 4.;
    pub const ZOOM_STEP: f32 = 1.25;

    /// The palette's height in a window this tall: never more than three
    /// fifths of the window, so a short window keeps space around the panel
    /// and its list scrolls sooner.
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
}

/// The colors a tag can take, by name. The library stores the `#RRGGBB`
/// value, and these are the values the Swift app stored, so a tag keeps its
/// color in both apps. A tag shows in the theme's color of the same name
/// ([`tag_color`]).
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

/// The theme's colors for tags, in the order of `TAG_COLORS`.
#[derive(Clone)]
struct TagColors([Hsla; TAG_COLORS.len()]);

impl Global for TagColors {}

/// How a tag with this stored color shows in the theme. A color that is not
/// in `TAG_COLORS` shows as it is.
pub fn tag_color(stored: Option<&str>, cx: &App) -> Option<Hsla> {
    let stored = stored?;
    TAG_COLORS
        .iter()
        .position(|(_, hex)| hex.eq_ignore_ascii_case(stored))
        .map(|index| cx.global::<TagColors>().0[index])
        .or_else(|| parse_hex(stored))
}

/// What a tag's chip tints. A light theme's is brighter than the side panels,
/// so the chip is a clean pastel.
pub fn chip_surface(cx: &App) -> Hsla {
    let theme = cx.global::<Theme>();
    if theme.mode.is_dark() {
        theme.colors.sidebar
    } else {
        raised(cx)
    }
}

/// A tag's name on its chip: the tag's color, moved only as far as it takes
/// to read.
pub fn chip_text(color: Hsla, chip: Hsla, cx: &App) -> Hsla {
    readable(color, chip, TEXT_CONTRAST, cx)
}

/// The outline of a tag's chip on a side panel. A light theme's chips are
/// nearly as bright as the panel, so the tag's color draws their edge, darker
/// where it is too pale to see on [`SHADED_PANEL`]. A dark theme's chips stand
/// out without one.
pub fn chip_border(color: Hsla, cx: &App) -> Hsla {
    let theme = cx.global::<Theme>();
    if theme.mode.is_dark() {
        transparent_black()
    } else {
        readable(color, rgb(SHADED_PANEL).into(), EDGE_CONTRAST, cx)
    }
}

/// `color`, moved toward black in Light Mode and toward white in Dark Mode
/// only until it has the contrast `least` on `background`.
fn readable(color: Hsla, background: Hsla, least: f32, cx: &App) -> Hsla {
    let end = if cx.global::<Theme>().mode.is_dark() {
        white()
    } else {
        black()
    };
    (0..=20)
        .map(|step| color.blend(end.opacity(step as f32 / 20.)))
        .find(|color| contrast(*color, background) >= least)
        .unwrap_or(end)
}

/// The least contrast of small text that WCAG calls readable.
const TEXT_CONTRAST: f32 = 4.5;
/// The least contrast WCAG asks of the edge of a control.
const EDGE_CONTRAST: f32 = 3.;
/// A neutral gray about as dark as the darkest side panel of a light theme,
/// so an edge that shows on it shows on every theme's panels.
const SHADED_PANEL: u32 = 0xd8d8d8;

/// The WCAG contrast ratio of two opaque colors, from 1 to 21.
fn contrast(a: Hsla, b: Hsla) -> f32 {
    let luminance = |color: Hsla| {
        let color = color.to_rgb();
        let linear = |part: f32| {
            if part <= 0.04045 {
                part / 12.92
            } else {
                ((part + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    };
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// How much of a tag's color its chip has.
pub const CHIP_TINT: f32 = 0.2;

/// The star of a favorite paper: gold under every theme, as a star is, on
/// a card's white sheet and beside a title.
pub fn star() -> Hsla {
    rgb(0xE3A008).into()
}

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
struct Themes(Vec<(Rc<ThemeConfig>, TagColors)>);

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
                    let config = serde_json::from_value(theme.clone())
                        .expect("themes.json holds theme configs");
                    let tags = TAG_COLORS.map(|(name, _)| {
                        theme["tags"][name]
                            .as_str()
                            .and_then(parse_hex)
                            .expect("each theme has a color for each tag color")
                    });
                    (Rc::new(config), TagColors(tags))
                })
                .collect(),
        )
    }

    fn of_mode(&self, mode: ThemeMode) -> impl Iterator<Item = &(Rc<ThemeConfig>, TagColors)> {
        self.0.iter().filter(move |(theme, _)| theme.mode == mode)
    }

    fn find(&self, name: Option<&str>, mode: ThemeMode) -> (Rc<ThemeConfig>, TagColors) {
        self.of_mode(mode)
            .find(|(theme, _)| Some(theme.name.as_ref()) == name)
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
        .map(|(theme, _)| theme.name.clone())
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
    let handwriting = Cow::Borrowed(paper_engine::text_box::FONT);
    if let Err(error) = cx.text_system().add_fonts(vec![handwriting]) {
        eprintln!("paper-app: cannot load the font of the text boxes: {error}");
    }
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
    let (light, light_tags) = themes.find(choice.light_theme.as_deref(), ThemeMode::Light);
    let (dark_theme, dark_tags) = themes.find(choice.dark_theme.as_deref(), ThemeMode::Dark);
    cx.set_global(Applied(dark));
    cx.set_global(if dark { dark_tags } else { light_tags });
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
        theme.radius = metrics::RADIUS;
        theme.radius_lg = metrics::CARD_RADIUS;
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

#[cfg(test)]
mod tests {
    use super::{TAG_COLORS, Themes};

    #[test]
    fn every_theme_tells_the_tag_colors_apart() {
        // `load` panics when a theme lacks a tag color.
        for (theme, tags) in Themes::load().0 {
            for (index, color) in tags.0.iter().enumerate() {
                let same = tags.0[..index].iter().position(|other| other == color);
                assert_eq!(
                    same.map(|same| (TAG_COLORS[same].0, TAG_COLORS[index].0)),
                    None,
                    "{}",
                    theme.name
                );
            }
        }
    }
}
