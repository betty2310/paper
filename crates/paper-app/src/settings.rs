//! The Settings window: General (what the metadata
//! services see, the topic list, and the updates) and Appearance (the color themes and
//! the two fonts). Every
//! change saves at once, as macOS settings do. One Settings window at most;
//! ⌘, brings it to the front.

use std::sync::Arc;

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::searchable_list::SearchableVec;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, IndexPath, Sizable as _, TitleBar,
    WindowExt as _,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use paper_engine::{Engine, Topic};

use crate::CloseTab;
use crate::icons;
use crate::theme::{self, Fonts, ThemeChoice, metrics};
use crate::update;

type FontSelect = SelectState<SearchableVec<String>>;

const SYSTEM: &str = " (System)";
/// The names of `metrics::TITLE_FONT` and `INTERFACE_FONT` in the lists.
#[cfg(target_os = "macos")]
const SYSTEM_SERIF: &str = "New York";
#[cfg(not(target_os = "macos"))]
const SYSTEM_SERIF: &str = metrics::TITLE_FONT;
#[cfg(target_os = "macos")]
const SYSTEM_SANS: &str = "San Francisco";
#[cfg(target_os = "windows")]
const SYSTEM_SANS: &str = "Segoe UI";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const SYSTEM_SANS: &str = "System";

const EMAIL_HELP: &str = "Sent in the user agent to Crossref and OpenAlex, as their polite usage rules ask. It gets you the faster request pool.";
const OPENALEX_HELP: &str = "Only needed if you have a key; lookups work without one.";
const ANTHROPIC_HELP: &str = "With a key, a dropped PDF that names no DOI and whose title finds nothing is read by Claude Haiku from an image of page 1. Stored in Paper's settings file on this computer.";
const JEV_HELP: &str = "With a key, every paper you add gets up to three tags from your topics, which TypeSafe's Jev model picks from its title, abstract, and keywords. Keys are at console.typesafe.ai.";
/// The choices of the Appearance list, and what `settings.json` saves.
const MODES: [(&str, Option<&str>); 3] = [
    ("System", None),
    ("Light", Some("light")),
    ("Dark", Some("dark")),
];
const THEME_HELP: &str =
    "System follows Light and Dark Mode in System Settings. Each mode shows its own theme.";
const FONTS_HELP: &str = "The title font sets paper titles in the list, the tabs, and the inspector. The interface font sets everything else.";
const UPDATES_HELP: &str = "Once a day Paper asks GitHub for a new version. When one is out, a button above the library installs it.";
const TOPICS_HELP: &str = "Jev gives each new paper up to three of these topics as tags. A description that says what a topic does not cover, such as “Not radar jamming”, keeps look-alike papers out.";

/// The open Settings window.
struct SettingsWindow(AnyWindowHandle);

impl Global for SettingsWindow {}

/// Opens the Settings window, or brings it to the front.
pub fn open(engine: Arc<Engine>, cx: &mut App) {
    if let Some(handle) = cx.try_global::<SettingsWindow>().map(|open| open.0)
        && handle
            .update(cx, |_, window, _| window.activate_window())
            .is_ok()
    {
        return;
    }
    let bounds = Bounds::centered(
        None,
        size(metrics::SETTINGS_WIDTH, metrics::SETTINGS_HEIGHT),
        cx,
    );
    gpui_kit::open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some(Pane::General.title().into()),
                appears_transparent: true,
                traffic_light_position: Some(point(px(12.), px(8.))),
            }),
            window_min_size: Some(size(
                metrics::SETTINGS_MIN_WIDTH,
                metrics::SETTINGS_MIN_HEIGHT,
            )),
            is_minimizable: false,
            ..TitleBar::window_options()
        },
        cx,
        move |window, cx| {
            cx.set_global(SettingsWindow(window.window_handle()));
            cx.new(|cx| SettingsView::new(engine, window, cx))
        },
    )
    .detach_and_log_err(cx);
}

/// Whether `id` is the Settings window, which may close without quitting.
pub fn is_settings_window(id: WindowId, cx: &App) -> bool {
    cx.try_global::<SettingsWindow>()
        .is_some_and(|open| open.0.window_id() == id)
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Pane {
    General,
    Appearance,
}

impl Pane {
    fn title(self) -> &'static str {
        match self {
            Pane::General => "General",
            Pane::Appearance => "Appearance",
        }
    }
}

pub struct SettingsView {
    engine: Arc<Engine>,
    pane: Pane,
    focus: FocusHandle,
    contact_email: Entity<InputState>,
    openalex_key: Entity<InputState>,
    anthropic_key: Entity<InputState>,
    jev_key: Entity<InputState>,
    title_font: Entity<FontSelect>,
    interface_font: Entity<FontSelect>,
    mode: Entity<FontSelect>,
    light_theme: Entity<FontSelect>,
    dark_theme: Entity<FontSelect>,
    _subscriptions: Vec<Subscription>,
}

impl SettingsView {
    fn new(engine: Arc<Engine>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = engine.settings();
        let contact_email = text_field(
            &settings.contact_email,
            "you@example.org",
            false,
            window,
            cx,
        );
        let openalex_key = text_field(&settings.openalex_api_key, "Optional", true, window, cx);
        let anthropic_key = text_field(&settings.anthropic_api_key, "Optional", true, window, cx);
        let jev_key = text_field(&settings.jev_api_key, "Optional", true, window, cx);
        let families: Vec<String> = cx
            .text_system()
            .all_font_names()
            .into_iter()
            .filter(|family| !family.starts_with('.'))
            .collect();
        let title_font = font_select(SYSTEM_SERIF, settings.title_font, &families, window, cx);
        let interface_font =
            font_select(SYSTEM_SANS, settings.interface_font, &families, window, cx);
        let mut subscriptions: Vec<Subscription> =
            [&contact_email, &openalex_key, &anthropic_key, &jev_key]
                .into_iter()
                .map(|input| {
                    cx.subscribe(input, |this, _, event: &InputEvent, cx| {
                        if matches!(event, InputEvent::Change) {
                            this.save_services(cx);
                        }
                    })
                })
                .collect();
        for (select, title) in [(&title_font, true), (&interface_font, false)] {
            subscriptions.push(cx.subscribe(
                select,
                move |this, _, event: &SelectEvent<SearchableVec<String>>, cx| {
                    let SelectEvent::Confirm(family) = event;
                    this.save_font(title, family.as_ref(), cx);
                },
            ));
        }
        let modes: Vec<String> = MODES.iter().map(|(label, _)| label.to_string()).collect();
        let saved_mode = MODES
            .iter()
            .position(|(_, saved)| *saved == settings.theme_mode.as_deref())
            .unwrap_or(0);
        let mode = choice_select(modes, saved_mode, window, cx);
        let theme_select =
            |dark: bool, saved: Option<&String>, window: &mut Window, cx: &mut Context<Self>| {
                let names: Vec<String> = theme::theme_names(dark, cx)
                    .into_iter()
                    .map(|name| name.to_string())
                    .collect();
                let selected = saved
                    .and_then(|saved| names.iter().position(|name| name == saved))
                    .unwrap_or(0);
                choice_select(names, selected, window, cx)
            };
        let light_theme = theme_select(false, settings.light_theme.as_ref(), window, cx);
        let dark_theme = theme_select(true, settings.dark_theme.as_ref(), window, cx);
        for select in [&mode, &light_theme, &dark_theme] {
            subscriptions.push(cx.subscribe(
                select,
                |this, _, _: &SelectEvent<SearchableVec<String>>, cx| this.save_theme(cx),
            ));
        }
        subscriptions.push(cx.observe(&update::updater(cx), |_, _, cx| cx.notify()));
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            engine,
            pane: Pane::General,
            focus,
            contact_email,
            openalex_key,
            anthropic_key,
            jev_key,
            title_font,
            interface_font,
            mode,
            light_theme,
            dark_theme,
            _subscriptions: subscriptions,
        }
    }

    fn show(&mut self, pane: Pane, window: &mut Window, cx: &mut Context<Self>) {
        self.pane = pane;
        window.set_window_title(pane.title());
        // A field on the pane that hides keeps no focus, so ⌘W still finds
        // the window.
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Saves the four service fields, trimmed, when one of them changed.
    fn save_services(&mut self, cx: &mut Context<Self>) {
        let value = |input: &Entity<InputState>| input.read(cx).value().trim().to_string();
        let mut settings = self.engine.settings();
        let before = settings.clone();
        settings.contact_email = value(&self.contact_email);
        settings.openalex_api_key = value(&self.openalex_key);
        settings.anthropic_api_key = value(&self.anthropic_key);
        settings.jev_api_key = value(&self.jev_key);
        if settings != before
            && let Err(error) = self.engine.update_settings(settings)
        {
            eprintln!("paper-app: cannot save the settings: {error}");
        }
    }

    /// Saves a font choice and redraws every window in it. The first item
    /// of each list is the system's font, which saves as `None`.
    fn save_font(&mut self, title: bool, family: Option<&String>, cx: &mut Context<Self>) {
        let family = family.filter(|family| !family.ends_with(SYSTEM)).cloned();
        let mut settings = self.engine.settings();
        if title {
            settings.title_font = family;
        } else {
            settings.interface_font = family;
        }
        let fonts = Fonts {
            title: settings.title_font.clone(),
            interface: settings.interface_font.clone(),
        };
        if let Err(error) = self.engine.update_settings(settings) {
            eprintln!("paper-app: cannot save the settings: {error}");
        }
        theme::set_fonts(fonts, cx);
    }

    fn edit_topics(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let engine = self.engine.clone();
        let editor = cx.new(|cx| TopicsEditor::new(engine, window, cx));
        window.open_dialog(cx, move |dialog, _, _| {
            let (add, save, ok) = (editor.clone(), editor.clone(), editor.clone());
            dialog
                .title("Topics")
                .w(metrics::TOPICS_WIDTH)
                .child(editor.clone())
                // Return saves, as the Save button does.
                .on_ok(move |_, _, cx| ok.update(cx, |editor, cx| editor.save(cx)))
                .footer(
                    div()
                        .w_full()
                        .flex()
                        .items_center()
                        .gap(metrics::GAP)
                        .child(
                            Button::new("add-topic")
                                .icon(IconName::Plus)
                                .label("Add Topic")
                                .ghost()
                                .on_click(move |_, window, cx| {
                                    add.update(cx, |editor, cx| editor.add(window, cx))
                                }),
                        )
                        .child(div().flex_1())
                        .child(
                            Button::new("cancel-topics")
                                .label("Cancel")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(Button::new("save-topics").label("Save").primary().on_click(
                            move |_, window, cx| {
                                if save.update(cx, |editor, cx| editor.save(cx)) {
                                    window.close_dialog(cx);
                                }
                            },
                        )),
                )
        });
    }

    fn pane_button(&self, pane: Pane, icon: Icon, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let selected = self.pane == pane;
        let (fill, accent, muted) = (theme.muted, theme.primary, theme.muted_foreground);
        div()
            .id(pane.title())
            .role(Role::Tab)
            .aria_label(pane.title())
            .w(metrics::PANE_BUTTON_WIDTH)
            .h(px(48.))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(3.))
            .rounded(px(6.))
            .when(selected, |button| button.bg(fill))
            .when(!selected, |button| button.hover(|button| button.bg(fill)))
            // A press on a button selects it; it does not move the window.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| this.show(pane, window, cx)))
            .child(
                icon.size_5()
                    .text_color(if selected { accent } else { muted }),
            )
            .child(div().text_size(px(11.)).child(pane.title()))
            .test_support()
    }

    fn general(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let library = self.engine.library_path();
        let path = std::fs::canonicalize(library)
            .unwrap_or_else(|_| library.to_path_buf())
            .display()
            .to_string();
        let muted = cx.theme().muted_foreground;
        vec![
            section(
                vec![
                    row("Contact email", field(&self.contact_email, false)),
                    caption(EMAIL_HELP, cx),
                ],
                cx,
            ),
            section(
                vec![
                    row("OpenAlex API key", field(&self.openalex_key, true)),
                    caption(OPENALEX_HELP, cx),
                ],
                cx,
            ),
            section(
                vec![
                    row("Anthropic API key", field(&self.anthropic_key, true)),
                    caption(ANTHROPIC_HELP, cx),
                ],
                cx,
            ),
            section(
                vec![
                    row("Jev API key", field(&self.jev_key, true)),
                    caption(JEV_HELP, cx),
                    row(
                        "Topics",
                        Button::new("edit-topics")
                            .label("Edit Topics…")
                            .small()
                            .on_click(
                                cx.listener(|this, _, window, cx| this.edit_topics(window, cx)),
                            ),
                    ),
                ],
                cx,
            ),
            section(
                vec![row(
                    "Library",
                    div().min_w_0().text_color(muted).truncate().child(path),
                )],
                cx,
            ),
            updates(cx),
        ]
    }

    /// Saves the mode and the two themes, and shows them at once.
    fn save_theme(&mut self, cx: &mut Context<Self>) {
        let picked =
            |select: &Entity<FontSelect>, cx: &App| select.read(cx).selected_value().cloned();
        let mode = picked(&self.mode, cx)
            .and_then(|label| MODES.iter().find(|(name, _)| *name == label))
            .and_then(|(_, saved)| saved.map(str::to_string));
        let mut settings = self.engine.settings();
        settings.theme_mode = mode;
        settings.light_theme = picked(&self.light_theme, cx);
        settings.dark_theme = picked(&self.dark_theme, cx);
        let choice = ThemeChoice::new(
            settings.theme_mode.as_deref(),
            settings.light_theme.clone(),
            settings.dark_theme.clone(),
        );
        if let Err(error) = self.engine.update_settings(settings) {
            eprintln!("paper-app: cannot save the settings: {error}");
        }
        theme::set_theme_choice(choice, cx);
    }

    fn appearance(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let select = |state: &Entity<FontSelect>, label: &'static str| {
            div()
                .w(metrics::FIELD_WIDTH)
                .child(Select::new(state).small().accessibility_label(label))
        };
        let themes = section(
            vec![
                row("Appearance", select(&self.mode, "Appearance")),
                row("Light theme", select(&self.light_theme, "Light theme")),
                row("Dark theme", select(&self.dark_theme, "Dark theme")),
                caption(THEME_HELP, cx),
            ],
            cx,
        );
        let theme = cx.theme();
        let (muted, title_font) = (theme.muted_foreground, theme::title_font(cx));
        vec![
            themes,
            section(
                vec![
                    row(
                        "Title font",
                        div().w(metrics::FIELD_WIDTH).child(
                            Select::new(&self.title_font)
                                .small()
                                .accessibility_label("Title font"),
                        ),
                    ),
                    row(
                        "Interface font",
                        div().w(metrics::FIELD_WIDTH).child(
                            Select::new(&self.interface_font)
                                .small()
                                .accessibility_label("Interface font"),
                        ),
                    ),
                    caption(FONTS_HELP, cx),
                ],
                cx,
            ),
            div()
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    div()
                        .px(px(10.))
                        .font_weight(FontWeight::BOLD)
                        .child("Preview"),
                )
                .child(section(
                    vec![
                        div()
                            .p(px(10.))
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .font_family(title_font)
                                    .text_size(px(20.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Attention Is All You Need"),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .text_color(muted)
                                    .child("Vaswani, Shazeer, Parmar, et al. · NeurIPS · 2017"),
                            )
                            .into_any_element(),
                    ],
                    cx,
                ))
                .into_any_element(),
        ]
    }
}

impl Render for SettingsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (foreground, border, bar) = (theme.foreground, theme.border, theme.title_bar);
        let background = theme::window_background(cx);
        let content = match self.pane {
            Pane::General => self.general(cx),
            Pane::Appearance => self.appearance(cx),
        };
        div()
            .id("settings")
            .track_focus(&self.focus)
            .on_action(cx.listener(|_, _: &CloseTab, window, _| window.remove_window()))
            .size_full()
            .flex()
            .flex_col()
            .bg(background)
            .text_color(foreground)
            .text_size(metrics::TEXT_SIZE)
            .child(
                div()
                    .flex_none()
                    .border_b_1()
                    .border_color(border)
                    // The title centers on the whole window, over the
                    // traffic lights' row; Windows and Linux add their
                    // window controls at its end.
                    .child(
                        TitleBar::new()
                            .h(metrics::SETTINGS_TITLE_HEIGHT)
                            .pl(px(0.))
                            .bg(bar)
                            .border_b_0()
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .justify_center()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(self.pane.title()),
                            ),
                    )
                    .child(
                        div()
                            .on_mouse_down(MouseButton::Left, |event, window, _| {
                                if event.click_count == 2 {
                                    window.titlebar_double_click();
                                } else {
                                    window.start_window_move();
                                }
                            })
                            .h(metrics::SETTINGS_TOOLBAR_HEIGHT)
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(4.))
                            .child(self.pane_button(Pane::General, IconName::Settings.into(), cx))
                            .child(self.pane_button(Pane::Appearance, icons::paintbrush(), cx)),
                    ),
            )
            .child(
                div()
                    .id("pane")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(20.))
                    .flex()
                    .flex_col()
                    .gap(metrics::SECTION_GAP)
                    .children(content),
            )
    }
}

/// The version, a check by hand, and the daily check. The caption says
/// what the last check found while there is news.
fn updates(cx: &App) -> AnyElement {
    let updater = update::updater(cx);
    let state = updater.read(cx);
    let (check, toggle) = (updater.clone(), updater.clone());
    let muted = cx.theme().muted_foreground;
    section(
        vec![
            row(
                "Version",
                div()
                    .flex()
                    .items_center()
                    .gap(metrics::GAP)
                    .child(
                        div()
                            .text_color(muted)
                            .child(update::current_version().to_string()),
                    )
                    .child(
                        Button::new("check-updates")
                            .label("Check Now")
                            .small()
                            .disabled(!state.can_check())
                            .on_click(move |_, _, cx| {
                                check.update(cx, |updater, cx| updater.check(cx));
                            }),
                    ),
            ),
            row(
                "Check for updates automatically",
                Switch::new("automatic-updates")
                    .small()
                    .checked(state.check_automatically())
                    .on_change(move |on, _, cx| {
                        toggle.update(cx, |updater, cx| updater.set_check_automatically(*on, cx));
                    }),
            ),
            caption(state.status_line().unwrap_or(UPDATES_HELP.into()), cx),
        ],
        cx,
    )
}

fn text_field(
    value: &str,
    placeholder: &str,
    masked: bool,
    window: &mut Window,
    cx: &mut Context<SettingsView>,
) -> Entity<InputState> {
    let (value, placeholder) = (value.to_string(), placeholder.to_string());
    cx.new(|cx| {
        InputState::new(window, cx)
            .masked(masked)
            .placeholder(placeholder)
            .default_value(value)
    })
}

/// The system's font first, then every installed family. A family picked
/// once and since removed still shows as picked.
fn font_select(
    system: &str,
    current: Option<String>,
    families: &[String],
    window: &mut Window,
    cx: &mut Context<SettingsView>,
) -> Entity<FontSelect> {
    let mut items = vec![format!("{system}{SYSTEM}")];
    if let Some(missing) = current.as_ref().filter(|family| !families.contains(family)) {
        items.push(missing.clone());
    }
    items.extend(families.iter().cloned());
    let selected = current
        .and_then(|family| items.iter().position(|item| *item == family))
        .unwrap_or(0);
    cx.new(|cx| {
        SelectState::new(
            SearchableVec::new(items),
            Some(IndexPath::new(selected)),
            window,
            cx,
        )
        .searchable(true)
    })
}

/// A short list to pick one item from, such as a theme.
fn choice_select(
    items: Vec<String>,
    selected: usize,
    window: &mut Window,
    cx: &mut Context<SettingsView>,
) -> Entity<FontSelect> {
    cx.new(|cx| {
        SelectState::new(
            SearchableVec::new(items),
            Some(IndexPath::new(selected)),
            window,
            cx,
        )
    })
}

/// A group of rows on a rounded card, as a grouped macOS form draws them.
fn section(rows: Vec<AnyElement>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let (fill, separator) = (theme.group_box, theme.border);
    div()
        .flex()
        .flex_col()
        .rounded(metrics::SECTION_RADIUS)
        .bg(fill)
        .border_1()
        .border_color(separator)
        .children(rows.into_iter().enumerate().map(|(index, row)| {
            div()
                .when(index > 0, |row| row.border_t_1().border_color(separator))
                .child(row)
        }))
        .into_any_element()
}

/// A label on the left and its control on the right.
fn row(label: &'static str, control: impl IntoElement) -> AnyElement {
    div()
        .min_h(metrics::ROW_HEIGHT)
        .px(px(10.))
        .flex()
        .items_center()
        .justify_between()
        .gap(metrics::GAP)
        .child(div().flex_none().child(label))
        .child(control)
        .into_any_element()
}

fn field(state: &Entity<InputState>, masked: bool) -> impl IntoElement {
    let input = Input::new(state).small();
    div()
        .w(metrics::FIELD_WIDTH)
        .child(if masked { input.mask_toggle() } else { input })
}

fn caption(text: impl Into<SharedString>, cx: &App) -> AnyElement {
    div()
        .px(px(10.))
        .py(px(8.))
        .text_size(metrics::CAPTION_SIZE)
        .line_height(px(16.))
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
        .into_any_element()
}

struct TopicRow {
    id: usize,
    name: Entity<InputState>,
    description: Entity<TextareaState>,
}

/// The library's topic list: the names automatic tags can have, each with
/// the description Jev reads to decide whether a paper is about it.
pub struct TopicsEditor {
    engine: Arc<Engine>,
    rows: Vec<TopicRow>,
    next_id: usize,
    error: Option<SharedString>,
    scroll: ScrollHandle,
}

impl TopicsEditor {
    fn new(engine: Arc<Engine>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let topics = engine.topics().unwrap_or_else(|error| {
            eprintln!("paper-app: cannot read the topics: {error}");
            Vec::new()
        });
        let mut editor = Self {
            engine,
            rows: Vec::new(),
            next_id: 0,
            error: None,
            scroll: ScrollHandle::new(),
        };
        for topic in topics {
            editor.push(topic.name, topic.description, window, cx);
        }
        editor
    }

    fn push(
        &mut self,
        name: String,
        description: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Topic name")
                .default_value(name)
        });
        let description = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 4)
                .placeholder("What it covers, and what it does not")
                .default_value(description)
        });
        self.rows.push(TopicRow {
            id: self.next_id,
            name,
            description,
        });
        self.next_id += 1;
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.push(String::new(), String::new(), window, cx);
        if let Some(row) = self.rows.last() {
            let focus = row.name.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        }
        // The new row is last; show it.
        self.scroll.scroll_to_bottom();
        cx.notify();
    }

    fn remove(&mut self, id: usize, cx: &mut Context<Self>) {
        self.rows.retain(|row| row.id != id);
        cx.notify();
    }

    /// Saves the list and returns whether the dialog may close. Rows left
    /// without a name are dropped; the engine refuses a name twice.
    fn save(&mut self, cx: &mut Context<Self>) -> bool {
        let topics: Vec<Topic> = self
            .rows
            .iter()
            .map(|row| Topic {
                name: row.name.read(cx).value().trim().to_string(),
                description: row.description.read(cx).value().trim().to_string(),
            })
            .filter(|topic| !topic.name.is_empty())
            .collect();
        match self.engine.set_topics(&topics) {
            Ok(()) => true,
            Err(error) => {
                self.error = Some(error.to_string().into());
                cx.notify();
                false
            }
        }
    }
}

impl Render for TopicsEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (muted, danger) = (theme.muted_foreground, theme.danger);
        let rows: Vec<AnyElement> = self
            .rows
            .iter()
            .map(|row| {
                let id = row.id;
                let name = row.name.read(cx).value();
                let label = if name.trim().is_empty() {
                    "Remove Topic".to_string()
                } else {
                    format!("Remove {}", name.trim())
                };
                div()
                    .flex()
                    .items_start()
                    .gap(metrics::GAP)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(Input::new(&row.name).small())
                            .child(Textarea::new(&row.description).small()),
                    )
                    .child(
                        Button::new(("remove-topic", id))
                            .icon(icons::circle_minus())
                            .tooltip(label)
                            .ghost()
                            .small()
                            .on_click(cx.listener(move |this, _, _, cx| this.remove(id, cx))),
                    )
                    .into_any_element()
            })
            .collect();
        div()
            .flex()
            .flex_col()
            .gap(metrics::GAP)
            .child(
                div()
                    .text_size(metrics::CAPTION_SIZE)
                    .line_height(px(16.))
                    .text_color(muted)
                    .child(TOPICS_HELP),
            )
            .child(
                div()
                    .id("topics")
                    .max_h(metrics::TOPICS_LIST_HEIGHT)
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .when(rows.is_empty(), |list| {
                        list.child(div().py(px(8.)).text_color(muted).child("No topics yet."))
                    })
                    .children(rows),
            )
            .when_some(self.error.clone(), |editor, error| {
                editor.child(div().text_color(danger).child(error))
            })
    }
}
