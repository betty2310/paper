//! The command palette: one field that finds papers and runs commands, as in
//! Zed and VS Code. A query that starts with `>` lists only commands.
//!
//! The palette knows nothing of the window's layout. The workspace draws it
//! over the window and acts on its [`PaletteEvent`]s.

use std::ops::Range;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::base::actions::{Cancel, Confirm};
use gpui_kit::component::command::{Command, CommandGroup, CommandItem, CommandState};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, IndexPath, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use paper_engine::{
    CollectionNode, Engine, ItemKind, ItemQuery, ItemRow, LookupStatus, Scope, Tag,
};
use paper_pdf::text::{fold_char, is_accent};

use crate::sidebar_menu::SidebarCommand;
use crate::theme::{TypeScale as _, metrics};
use crate::workspace::OpenIn;
use crate::{
    AddByDoi, AddDoiToPaper, AttachPdf, CheckForUpdates, ChooseBeside, CloseTab, CopyAsLatex,
    CopyBibtex, CopyDoi, DeletePaper, EditPaper, ExportPdf, FindPdf, FitWidth, ImportPdfs,
    KeepAsDocument, MergeDuplicates, NewCollection, NewPaper, NextTab, OpenBeside, OpenPdf,
    OpenSelected, OpenSettings, PreviousTab, Quit, RenamePaper, RetryLookup, RevealPdf,
    SeparatePanes, SplitRight, SwapPanes, SwitchPane, TagWithTopics, ToggleFavorite,
    ToggleFullScreen, ToggleRead, ZoomIn, ZoomOut,
};

const KEY_CONTEXT: &str = "Palette";

/// ⌘Return opens the highlighted paper beside the PDF in front.
pub fn key_bindings() -> Vec<KeyBinding> {
    let key = if cfg!(target_os = "macos") {
        "cmd-enter"
    } else {
        "ctrl-enter"
    };
    // As deep as the field, whose own ⌘Return would win over the palette's.
    vec![KeyBinding::new(key, OpenBeside, Some("Palette > Input"))]
}

/// A query that starts with this lists only commands.
pub const COMMAND_PREFIX: &str = ">";

/// The papers an empty query lists, and the most any query lists.
const FIRST_PAPERS: usize = 6;
const MAX_PAPERS: usize = 50;

pub enum PaletteEvent {
    /// Open the paper, or show it in the library when it has no PDF.
    OpenPaper(Box<ItemRow>, OpenIn),
    ShowScope(Scope),
    /// Put the paper the commands act on in a collection or under a tag,
    /// or take it out.
    Change(Membership),
    /// Change the collection or tag the library shows.
    Sidebar(SidebarCommand),
    /// Run the action where the focus was before the palette opened, so a
    /// command reaches the view the user was in.
    Run(Rc<dyn Action>),
    Dismissed,
}

/// What the window shows now, so the palette lists only commands that work.
pub struct PaletteContext {
    pub reading: bool,
    /// Find only papers, to open one beside the PDF in front.
    pub beside: bool,
    /// How many PDFs the split in front shows: two, or one twice.
    pub split: Option<usize>,
    pub has_tabs: bool,
    /// The paper the paper commands act on: the selected card, or the paper
    /// of the reader tab in front.
    pub paper: Option<ItemRow>,
    /// The list the library shows. A collection or a tag gets commands.
    pub scope: Scope,
    /// Some PDF is in the library more than once.
    pub has_duplicates: bool,
}

/// A change to the collections or tags of one paper.
#[derive(Clone)]
pub enum Membership {
    Collection {
        id: String,
        add: bool,
    },
    Tag {
        name: String,
        add: bool,
    },
    /// Ask for a name, make the collection, and put the paper in it.
    NewCollection,
    /// Ask for a name and tag the paper with it.
    NewTag,
}

/// What a command row shows before its label.
#[derive(Clone)]
enum Glyph {
    Icon(Box<Icon>),
    /// A tag's color dot, as in the sidebar. A tag with no color gets the
    /// theme's muted color.
    Dot(Option<Hsla>),
}

#[derive(Clone)]
enum Run {
    Action(Rc<dyn Action>),
    Scope(Scope),
    Change(Membership),
    Sidebar(SidebarCommand),
}

struct PaletteCommand {
    label: SharedString,
    glyph: Glyph,
    run: Run,
}

/// The groups the list shows now, in order. A group with no rows is left
/// out, so a row's section index points into this list.
#[derive(Clone, Copy, PartialEq)]
enum Section {
    Papers,
    Commands,
}

pub struct CommandPalette {
    engine: Arc<Engine>,
    state: Entity<CommandState>,
    /// The palette's own field, larger than the one `Command` draws.
    input: Entity<InputState>,
    commands: Vec<PaletteCommand>,
    /// Where a paper opens.
    place: OpenIn,
    papers: Vec<ItemRow>,
    /// The commands that match the query, best first: the index into
    /// `commands` and the byte ranges of the label to highlight.
    matches: Vec<(usize, Vec<Range<usize>>)>,
    /// The words of the paper query, for the title highlights.
    words: Vec<String>,
    sections: Vec<Section>,
    _input_events: Subscription,
}

impl EventEmitter<PaletteEvent> for CommandPalette {}

impl CommandPalette {
    pub fn new(
        engine: Arc<Engine>,
        context: PaletteContext,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let state = cx.new(|cx| CommandState::new(window, cx));
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(if context.beside {
                "Search for a paper to open beside this one"
            } else {
                "Search papers, or type > for commands"
            })
        });
        input.update(cx, |input, cx| {
            input.set_value(query.to_string(), window, cx);
            input.focus(window, cx);
        });
        let input_events = cx.subscribe_in(
            &input,
            window,
            |this, input, event: &InputEvent, window, cx| {
                if let InputEvent::Change = event {
                    let query = input.read(cx).value();
                    this.search(&query);
                    // `Command` has no field of its own here; its query only
                    // moves the highlight back to the first row.
                    this.state
                        .update(cx, |state, cx| state.set_query(query, window, cx));
                    cx.notify();
                }
            },
        );
        let (commands, place) = if context.beside {
            (Vec::new(), OpenIn::Beside)
        } else {
            (commands(&engine, &context, cx), OpenIn::Tab)
        };
        let mut palette = Self {
            engine,
            state,
            input,
            commands,
            place,
            papers: Vec::new(),
            matches: Vec::new(),
            words: Vec::new(),
            sections: Vec::new(),
            _input_events: input_events,
        };
        palette.search(query);
        palette
    }

    fn search(&mut self, query: &str) {
        let query = query.trim_start();
        let (paper_query, command_query) = match query.strip_prefix(COMMAND_PREFIX) {
            Some(rest) => (None, rest.trim()),
            None => (Some(query.trim()), query.trim()),
        };
        self.papers = match paper_query {
            None => Vec::new(),
            Some(text) => {
                let query = ItemQuery {
                    text: text.to_string(),
                    ..ItemQuery::default()
                };
                let mut papers = self.engine.list_items(&query).unwrap_or_else(|error| {
                    eprintln!("paper-app: cannot search the library: {error}");
                    Vec::new()
                });
                // The search also matches abstracts and notes. A paper whose
                // title holds more of the words comes first; the sort is
                // stable, so the library's order breaks ties.
                let words = plain_words(text);
                papers.sort_by_key(|paper| {
                    std::cmp::Reverse(word_prefix_ranges(&paper.title, &words).len())
                });
                if self.place == OpenIn::Beside {
                    papers.retain(|paper| paper.has_pdf);
                }
                papers.truncate(if text.is_empty() {
                    FIRST_PAPERS
                } else {
                    MAX_PAPERS
                });
                papers
            }
        };
        self.words = plain_words(paper_query.unwrap_or_default());
        let mut matches: Vec<(i32, usize, Vec<Range<usize>>)> = self
            .commands
            .iter()
            .enumerate()
            .filter_map(|(index, command)| {
                fuzzy_match(command_query, &command.label)
                    .map(|(score, ranges)| (score, index, ranges))
            })
            .collect();
        // Stable, so equal scores keep the table's order.
        matches.sort_by_key(|(score, _, _)| std::cmp::Reverse(*score));
        self.matches = matches
            .into_iter()
            .map(|(_, index, ranges)| (index, ranges))
            .collect();
    }

    fn confirm(&mut self, path: IndexPath, cx: &mut Context<Self>) {
        let event = match self.sections.get(path.section) {
            Some(Section::Papers) => self
                .papers
                .get(path.row)
                .map(|paper| PaletteEvent::OpenPaper(Box::new(paper.clone()), self.place)),
            Some(Section::Commands) => {
                self.matches
                    .get(path.row)
                    .map(|(index, _)| match &self.commands[*index].run {
                        Run::Action(action) => PaletteEvent::Run(action.clone()),
                        Run::Scope(scope) => PaletteEvent::ShowScope(scope.clone()),
                        Run::Change(change) => PaletteEvent::Change(change.clone()),
                        Run::Sidebar(command) => PaletteEvent::Sidebar(command.clone()),
                    })
            }
            None => None,
        };
        if let Some(event) = event {
            cx.emit(event);
        }
    }

    fn paper_item(&self, paper: &ItemRow) -> CommandItem {
        let title = SharedString::from(paper.title.clone());
        let highlights = word_prefix_ranges(&paper.title, &self.words);
        // The card's own line, so a document or a paper without details has
        // a second line too, and every paper row is as tall.
        let subtitle: SharedString = crate::cards::meta_line(paper).into();
        let icon = if paper.has_pdf {
            IconName::FileText
        } else {
            IconName::File
        };
        let label = title.clone();
        CommandItem::new().label(label).child(move |_, cx| {
            let theme = cx.theme();
            let muted = theme.muted_foreground;
            row(metrics::PALETTE_PAPER_LINES)
                .child(
                    Icon::new(icon.clone())
                        .size(metrics::PALETTE_ICON)
                        .text_color(muted),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(metrics::HAIR)
                        .child(
                            div()
                                .font_family(crate::theme::title_font(cx))
                                .text_body()
                                .truncate()
                                .child(highlighted(title.clone(), &highlights, cx)),
                        )
                        .when(!subtitle.is_empty(), |column| {
                            column.child(
                                div()
                                    .text_small()
                                    .text_color(muted)
                                    .truncate()
                                    .child(subtitle.clone()),
                            )
                        }),
                )
        })
    }

    fn command_item(&self, command: &PaletteCommand, ranges: &[Range<usize>]) -> CommandItem {
        let (label, glyph, ranges) = (
            command.label.clone(),
            command.glyph.clone(),
            ranges.to_vec(),
        );
        let action = match &command.run {
            Run::Action(action) => Some(action.clone()),
            Run::Scope(_) | Run::Change(_) | Run::Sidebar(_) => None,
        };
        CommandItem::new()
            .label(label.clone())
            .child(move |window, cx| {
                let muted = cx.theme().muted_foreground;
                row(metrics::PALETTE_COMMAND_LINES)
                    .text_body()
                    .child(match &glyph {
                        Glyph::Icon(icon) => icon
                            .clone()
                            .size(metrics::PALETTE_ICON)
                            .text_color(muted)
                            .into_any_element(),
                        Glyph::Dot(color) => div()
                            .size(metrics::PALETTE_ICON)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .size(metrics::TAG_DOT)
                                    .rounded_full()
                                    .bg(color.unwrap_or(muted)),
                            )
                            .into_any_element(),
                    })
                    .child(div().flex_1().min_w_0().truncate().child(highlighted(
                        label.clone(),
                        &ranges,
                        cx,
                    )))
                    .when_some(
                        action.as_ref().and_then(|action| {
                            Kbd::binding_for_action(action.as_ref(), None, window)
                        }),
                        |row, kbd| {
                            row.child(
                                div()
                                    .flex_none()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(kbd.appearance(false)),
                            )
                        },
                    )
            })
    }
}

impl Render for CommandPalette {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = cx.entity().downgrade();
        let window_height = window.viewport_size().height;
        let height = metrics::popup_height(window_height);
        let input = self.input.clone();
        let mut command = Command::new(&self.state)
            .searchable(false)
            .filterable(false)
            .header(move |_, _, cx| {
                field(
                    Input::new(&input).aria_label("Command palette"),
                    IconName::Search,
                    cx,
                )
            })
            // The panel keeps one height, and the list fills it under the
            // field: a long list scrolls, and a short one leaves space below.
            .h(height)
            .max_h(height)
            .on_confirm(move |path, _, cx| {
                let _ = palette.update(cx, |palette, cx| palette.confirm(path, cx));
            })
            .empty(|_, _, cx| {
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_body()
                    .text_color(cx.theme().muted_foreground)
                    .child("No papers or commands match.")
            });
        self.sections.clear();
        if !self.papers.is_empty() {
            let items: Vec<CommandItem> = self
                .papers
                .iter()
                .map(|paper| self.paper_item(paper))
                .collect();
            command = command.group(CommandGroup::new().label("Papers").items(items));
            self.sections.push(Section::Papers);
        }
        if !self.matches.is_empty() {
            let items: Vec<CommandItem> = self
                .matches
                .iter()
                .map(|(index, ranges)| self.command_item(&self.commands[*index], ranges))
                .collect();
            command = command.group(CommandGroup::new().label("Commands").items(items));
            self.sections.push(Section::Commands);
        }
        // The whole window: a click outside the panel closes the palette and
        // reaches nothing under it.
        div()
            .id("command-palette")
            .key_context(KEY_CONTEXT)
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .flex_col()
            .items_center()
            .pt(metrics::popup_top(window_height))
            // Escape closes the palette at once, also with text in the field.
            .capture_action(cx.listener(|_, _: &Cancel, _, cx| {
                cx.stop_propagation();
                cx.emit(PaletteEvent::Dismissed);
            }))
            // The app binds enter to OpenSelected in every context, and GPUI
            // ranks that binding above the palette's own. Enter here picks
            // the highlighted row.
            .capture_action(|_: &OpenSelected, window, cx| {
                cx.stop_propagation();
                window.dispatch_action(Box::new(Confirm { secondary: false }), cx);
            })
            // The same row, beside the PDF the user reads.
            .capture_action(cx.listener(|palette, _: &OpenBeside, window, cx| {
                cx.stop_propagation();
                palette.place = OpenIn::Beside;
                window.dispatch_action(Box::new(Confirm { secondary: false }), cx);
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.emit(PaletteEvent::Dismissed)),
            )
            .child(
                div()
                    .w(metrics::POPUP_WIDTH)
                    .max_w(relative(0.9))
                    .rounded(metrics::POPUP_RADIUS)
                    .shadow_xl()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    // `Command` draws itself on the theme's raised surface,
                    // `popover`, with the theme's border.
                    .child(command.rounded(metrics::POPUP_RADIUS)),
            )
    }
}

/// The large field at the top of the palette and of the Add Paper by DOI
/// popup: borderless, on the panel's own surface, with a rule under it.
pub fn field(input: Input, icon: impl Into<Icon>, cx: &App) -> Div {
    let theme = cx.theme();
    let icon: Icon = icon.into();
    // The row holds the height: `Input` keeps its own height for its size.
    div()
        .flex_none()
        .h(metrics::POPUP_FIELD_HEIGHT)
        .flex()
        .items_center()
        .px(metrics::POPUP_INSET)
        .border_b_1()
        .border_color(theme.border)
        .child(
            input
                .large()
                .appearance(false)
                .p_0()
                .text_title()
                .gap(metrics::GAP)
                .prefix(
                    icon.size(metrics::PALETTE_ICON)
                        .text_color(theme.muted_foreground),
                ),
        )
}

/// A palette row's content: its icon, and its text of `lines` height.
fn row(lines: Pixels) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .gap(metrics::GAP)
        .h(lines)
        .my(metrics::PALETTE_ROW_PADDING)
}

fn action(label: &str, icon: impl Into<Icon>, action: impl Action) -> PaletteCommand {
    PaletteCommand {
        label: label.to_string().into(),
        glyph: Glyph::Icon(Box::new(icon.into())),
        run: Run::Action(Rc::new(action)),
    }
}

/// Every command the window can run now.
fn commands(engine: &Engine, context: &PaletteContext, cx: &App) -> Vec<PaletteCommand> {
    fn go_to(label: String, glyph: Glyph, scope: Scope) -> PaletteCommand {
        PaletteCommand {
            label: label.into(),
            glyph,
            run: Run::Scope(scope),
        }
    }
    let mut commands = Vec::new();
    if context.reading {
        commands.extend([
            action("Zoom In", IconName::Plus, ZoomIn),
            action("Zoom Out", IconName::Minus, ZoomOut),
            action("Fit Width", IconName::Maximize, FitWidth),
            action("Pin a Box", Lucide::Pin, crate::reader::PinBox),
            action("Add Text Box", Lucide::Type, crate::reader::AddTextBox),
            action("Copy Selection as LaTeX", Lucide::Sigma, CopyAsLatex),
            action("Present", Lucide::Presentation, crate::Present),
        ]);
        match context.split {
            None => commands.push(action("Split Right", Lucide::Columns2, SplitRight)),
            Some(shown) => {
                commands.extend([
                    action("Switch Pane", Lucide::Columns2, SwitchPane),
                    action("Swap Panes", Lucide::ArrowLeftRight, SwapPanes),
                ]);
                if shown > 1 {
                    commands.push(action(
                        "Separate Panes into Tabs",
                        Lucide::Columns2,
                        SeparatePanes,
                    ));
                }
            }
        }
        commands.extend([
            action(
                "Choose a Paper Beside\u{2026}",
                Lucide::Columns2,
                ChooseBeside,
            ),
            action(
                if context.split.is_some() {
                    "Close Pane"
                } else {
                    "Close Tab"
                },
                IconName::Close,
                CloseTab,
            ),
        ]);
    }
    if context.has_tabs {
        commands.extend([
            action("Show Next Tab", IconName::ArrowRight, NextTab),
            action("Show Previous Tab", IconName::ArrowLeft, PreviousTab),
        ]);
    }
    commands.extend([
        action("Add Paper by DOI…", IconName::Plus, AddByDoi),
        action("Open PDF…", Lucide::FolderOpen, OpenPdf),
        action("Import PDFs…", Lucide::Import, ImportPdfs),
        action("New Document…", Lucide::FilePlus, NewPaper),
    ]);
    if context.has_duplicates {
        commands.push(action(
            "Merge Duplicate PDFs…",
            Lucide::Files,
            MergeDuplicates,
        ));
    }
    commands.extend([
        action("New Collection", Lucide::FolderPlus, NewCollection),
        action("Toggle Full Screen", Lucide::Fullscreen, ToggleFullScreen),
    ]);
    let fixed: [(&str, Icon, Scope); 6] = [
        ("All Papers", IconName::BookOpen.into(), Scope::All),
        ("Unread", IconName::Eye.into(), Scope::Unread),
        (
            "Recently Added",
            IconName::Calendar.into(),
            Scope::RecentlyAdded,
        ),
        ("Documents", Lucide::FilePen.into(), Scope::Documents),
        ("No PDF", IconName::File.into(), Scope::NoPdf),
        (
            "Needs Metadata",
            IconName::TriangleAlert.into(),
            Scope::NeedsMetadata,
        ),
    ];
    commands.extend(fixed.into_iter().map(|(name, icon, scope)| {
        go_to(format!("Go to {name}"), Glyph::Icon(Box::new(icon)), scope)
    }));
    let collections = engine.collection_tree().unwrap_or_default();
    let tags = engine.tags().unwrap_or_default();
    if let Some(paper) = &context.paper {
        commands.extend(paper_commands(paper, &collections, &tags, cx));
    }
    commands.extend(scope_commands(&context.scope, &collections, &tags));
    commands.extend(collections.into_iter().map(|node| {
        go_to(
            format!("Go to Collection: {}", node.name),
            Glyph::Icon(Box::new(IconName::Folder.into())),
            Scope::Collection { id: node.id },
        )
    }));
    commands.extend(tags.into_iter().map(|tag| {
        let color = crate::theme::tag_color(tag.color.as_deref(), cx);
        go_to(
            format!("Go to Tag: {}", tag.name),
            Glyph::Dot(color),
            Scope::Tag { id: tag.id },
        )
    }));
    commands.extend([
        action("Open Settings", IconName::Settings, OpenSettings),
        action("Check for Updates", IconName::ArrowUp, CheckForUpdates),
        action("Quit Paper", IconName::WindowClose, Quit),
    ]);
    commands
}

/// What the paper menu offers, as commands on the paper the palette was
/// opened for.
fn paper_commands(
    paper: &ItemRow,
    collections: &[CollectionNode],
    tags: &[Tag],
    cx: &App,
) -> Vec<PaletteCommand> {
    fn change(label: String, glyph: Glyph, change: Membership) -> PaletteCommand {
        PaletteCommand {
            label: label.into(),
            glyph,
            run: Run::Change(change),
        }
    }
    let mut commands = vec![action(
        "Edit Paper Details\u{2026}",
        Lucide::PencilLine,
        EditPaper,
    )];
    if paper.kind == ItemKind::Document {
        commands.push(action(
            "Rename\u{2026}",
            Lucide::TextCursorInput,
            RenamePaper,
        ));
    }
    if crate::item_menu::can_retry(paper) {
        commands.push(action("Retry Lookup", Lucide::RotateCw, RetryLookup));
    }
    if paper.doi.is_none() {
        commands.push(action("Add DOI\u{2026}", Lucide::ScanSearch, AddDoiToPaper));
        if paper.lookup_status == LookupStatus::Failed {
            commands.push(action("Keep as Document", Lucide::FilePen, KeepAsDocument));
        }
    }
    if !paper.has_pdf {
        if paper.doi.is_some() {
            commands.push(action("Find PDF", Lucide::FileSearch, FindPdf));
        }
        commands.push(action("Attach PDF\u{2026}", Lucide::Paperclip, AttachPdf));
    }
    commands.push(if paper.favorite {
        action("Remove from Favorites", IconName::StarOff, ToggleFavorite)
    } else {
        action("Add to Favorites", IconName::Star, ToggleFavorite)
    });
    if paper.has_pdf {
        commands.push(if crate::item_menu::is_read(paper) {
            action("Mark as Unread", Lucide::CircleDot, ToggleRead)
        } else {
            action("Mark as Read", Lucide::CircleCheck, ToggleRead)
        });
    }
    commands.push(action("Copy BibTeX", IconName::Copy, CopyBibtex));
    if paper.doi.is_some() {
        commands.push(action("Copy DOI", Lucide::Link, CopyDoi));
    }
    if paper.has_pdf {
        commands.push(action(
            crate::item_menu::REVEAL_PDF_COMMAND,
            Lucide::FolderSearch,
            RevealPdf,
        ));
        commands.push(action(
            "Export PDF with Annotations\u{2026}",
            Lucide::FileDown,
            ExportPdf,
        ));
    }
    for node in collections {
        let add = !paper.collection_ids.contains(&node.id);
        let label = if add {
            format!("Add to Collection: {}", node.name)
        } else {
            format!("Remove from Collection: {}", node.name)
        };
        commands.push(change(
            label,
            Glyph::Icon(Box::new(IconName::Folder.into())),
            Membership::Collection {
                id: node.id.clone(),
                add,
            },
        ));
    }
    commands.push(change(
        "Add to New Collection\u{2026}".into(),
        Glyph::Icon(Box::new(Lucide::FolderPlus.into())),
        Membership::NewCollection,
    ));
    for tag in tags {
        let add = !paper.tag_ids.contains(&tag.id);
        let label = if add {
            format!("Add Tag: {}", tag.name)
        } else {
            format!("Remove Tag: {}", tag.name)
        };
        let color = crate::theme::tag_color(tag.color.as_deref(), cx);
        commands.push(change(
            label,
            Glyph::Dot(color),
            Membership::Tag {
                name: tag.name.clone(),
                add,
            },
        ));
    }
    commands.push(change(
        "Add New Tag\u{2026}".into(),
        Glyph::Icon(Box::new(Lucide::Tag.into())),
        Membership::NewTag,
    ));
    commands.push(action("Tag with Topics", Lucide::Sparkles, TagWithTopics));
    commands.push(action(
        "Delete Paper\u{2026}",
        crate::icons::trash(),
        DeletePaper,
    ));
    commands
}

/// `text` with the `ranges` drawn in the theme's color for matched text.
fn highlighted(text: SharedString, ranges: &[Range<usize>], cx: &App) -> StyledText {
    let style = HighlightStyle {
        color: Some(cx.theme().list_highlight_foreground),
        ..HighlightStyle::default()
    };
    StyledText::new(text).with_highlights(ranges.iter().map(|range| (range.clone(), style)))
}

/// What a collection's or a tag's menu in the sidebar offers, as commands
/// on the one the library shows.
fn scope_commands(
    scope: &Scope,
    collections: &[CollectionNode],
    tags: &[Tag],
) -> Vec<PaletteCommand> {
    fn sidebar(label: String, icon: impl Into<Icon>, command: SidebarCommand) -> PaletteCommand {
        PaletteCommand {
            label: label.into(),
            glyph: Glyph::Icon(Box::new(icon.into())),
            run: Run::Sidebar(command),
        }
    }
    match scope {
        Scope::Collection { id } => {
            let Some(node) = collections.iter().find(|node| &node.id == id) else {
                return Vec::new();
            };
            let name = &node.name;
            vec![
                sidebar(
                    format!("New Subcollection in Collection: {name}"),
                    Lucide::FolderPlus,
                    SidebarCommand::NewCollection {
                        parent: Some(id.clone()),
                    },
                ),
                sidebar(
                    format!("Export BibTeX of Collection: {name}"),
                    Lucide::FileDown,
                    SidebarCommand::ExportBibtex {
                        collection: id.clone(),
                    },
                ),
                sidebar(
                    format!("Tag Collection with Topics: {name}"),
                    Lucide::Sparkles,
                    SidebarCommand::TagWithTopics {
                        collection: id.clone(),
                    },
                ),
                sidebar(
                    format!("Rename Collection: {name}"),
                    Lucide::PencilLine,
                    SidebarCommand::Rename(scope.clone()),
                ),
                sidebar(
                    format!("Delete Collection: {name}"),
                    crate::icons::trash(),
                    SidebarCommand::Delete(scope.clone()),
                ),
            ]
        }
        Scope::Tag { id } => {
            let Some(tag) = tags.iter().find(|tag| &tag.id == id) else {
                return Vec::new();
            };
            let name = &tag.name;
            vec![
                sidebar(
                    format!("Rename Tag: {name}"),
                    Lucide::PencilLine,
                    SidebarCommand::Rename(scope.clone()),
                ),
                sidebar(
                    format!("Delete Tag: {name}"),
                    crate::icons::trash(),
                    SidebarCommand::Delete(scope.clone()),
                ),
            ]
        }
        _ => Vec::new(),
    }
}

/// Matches `query` against `label` as Zed's palette does: the query's
/// characters must appear in the label in order, ignoring case, accents, and
/// spaces.
/// Of all the ways they appear, it picks the one that scores best: a match
/// at a word start or right after the previous match scores more. Returns
/// the score and the byte ranges of the matched characters. An empty query
/// matches every label with no ranges.
fn fuzzy_match(query: &str, label: &str) -> Option<(i32, Vec<Range<usize>>)> {
    const MATCH: i32 = 1;
    const WORD_START: i32 = 8;
    const CONSECUTIVE: i32 = 4;
    let query: Vec<char> = plain(query)
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if query.is_empty() {
        return Some((0, Vec::new()));
    }
    // The label's letters, each with the bytes of the accents after it.
    let mut chars: Vec<(Range<usize>, char)> = Vec::new();
    for (start, c) in label.char_indices() {
        let end = start + c.len_utf8();
        let mut letter = None;
        fold_char(c, |part| {
            letter.get_or_insert(part);
        });
        match (letter, chars.last_mut()) {
            (Some(letter), Some((bytes, _))) if is_accent(letter) => bytes.end = end,
            (letter, _) => chars.push((start..end, letter.unwrap_or(c))),
        }
    }
    let word_start: Vec<bool> = (0..chars.len())
        .map(|j| j == 0 || !chars[j - 1].1.is_alphanumeric())
        .collect();
    // best[i][j]: the best score with query[..=i] matched and query[i] at
    // label character j; from[i][j]: where query[i - 1] went for it.
    let (m, n) = (query.len(), chars.len());
    let mut best = vec![vec![None::<i32>; n]; m];
    let mut from = vec![vec![0usize; n]; m];
    for i in 0..m {
        // The best score of query[..i] at any character before j - 1, and
        // where it was.
        let mut earlier: Option<(i32, usize)> = None;
        for j in 0..n {
            if i > 0
                && j >= 2
                && let Some(score) = best[i - 1][j - 2]
                && earlier.is_none_or(|(top, _)| score > top)
            {
                earlier = Some((score, j - 2));
            }
            if chars[j].1 != query[i] {
                continue;
            }
            let gain = MATCH + if word_start[j] { WORD_START } else { 0 };
            if i == 0 {
                best[i][j] = Some(gain);
                continue;
            }
            let adjacent = (j >= 1)
                .then(|| best[i - 1][j - 1])
                .flatten()
                .map(|score| (score + CONSECUTIVE, j - 1));
            let previous = [adjacent, earlier]
                .into_iter()
                .flatten()
                .max_by_key(|(score, _)| *score);
            if let Some((score, k)) = previous {
                best[i][j] = Some(score + gain);
                from[i][j] = k;
            }
        }
    }
    let (mut score, mut j) = (0..n)
        .filter_map(|j| best[m - 1][j].map(|score| (score, j)))
        .max_by_key(|(score, _)| *score)?;
    let mut positions = vec![0; m];
    for i in (0..m).rev() {
        positions[i] = j;
        j = from[i][j];
    }
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for position in positions {
        let bytes = chars[position].0.clone();
        match ranges.last_mut() {
            Some(range) if range.end == bytes.start => range.end = bytes.end,
            _ => ranges.push(bytes),
        }
    }
    // A shorter label with the same matches is the closer one.
    score -= n as i32 / 8;
    Some((score, ranges))
}

/// `text` in lowercase and without its accents, as the library search
/// compares text.
pub fn plain(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    for c in text.chars() {
        fold_char(c, |part| {
            if !is_accent(part) {
                plain.push(part);
            }
        });
    }
    plain
}

fn plain_words(text: &str) -> Vec<String> {
    plain(text).split_whitespace().map(str::to_string).collect()
}

/// The byte ranges of `text` where a word starts with one of `words`, which
/// are [`plain`]. The library search matches each word as a prefix, so these
/// are the parts of a title that matched.
fn word_prefix_ranges(text: &str, words: &[String]) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut previous: Option<char> = None;
    for (start, c) in text.char_indices().filter(|&(_, c)| !is_accent(c)) {
        let at_word_start = c.is_alphanumeric() && previous.is_none_or(|p| !p.is_alphanumeric());
        previous = Some(c);
        if !at_word_start {
            continue;
        }
        let longest = words
            .iter()
            .filter_map(|word| prefix_len(&text[start..], word))
            .max();
        if let Some(len) = longest {
            ranges.push(start..start + len);
        }
    }
    ranges
}

/// The byte length of the part of `text` that `prefix` ([`plain`]) starts,
/// ignoring case and accents, or `None` when `text` does not start with it.
fn prefix_len(text: &str, prefix: &str) -> Option<usize> {
    let mut wanted = prefix.chars();
    for (at, c) in text.char_indices() {
        if wanted.as_str().is_empty() && !is_accent(c) {
            return Some(at);
        }
        let mut same = true;
        fold_char(c, |part| {
            same &= is_accent(part) || wanted.next() == Some(part)
        });
        if !same {
            return None;
        }
    }
    wanted.as_str().is_empty().then_some(text.len())
}

#[cfg(test)]
mod tests {
    use super::{fuzzy_match, plain_words, word_prefix_ranges};

    fn matched<'a>(label: &'a str, query: &str) -> Vec<&'a str> {
        let (_, ranges) = fuzzy_match(query, label).expect("matches");
        ranges.into_iter().map(|range| &label[range]).collect()
    }

    #[test]
    fn fuzzy_match_needs_every_character_in_order() {
        assert_eq!(matched("Zoom In", "zi"), ["Z", "I"]);
        assert_eq!(matched("Go to Unread", "unr"), ["Unr"]);
        // The first "t" and "a" in order are in "to" and "Tag"; the word
        // starts win.
        assert_eq!(matched("Go to Tag: to-read", "go tag"), ["Go", "Tag"]);
        assert!(fuzzy_match("iz", "Zoom In").is_none());
        assert!(fuzzy_match("settingsx", "Open Settings").is_none());
    }

    #[test]
    fn word_starts_rank_above_letters_inside_words() {
        let score = |label| fuzzy_match("fw", label).expect("matches").0;
        assert!(score("Fit Width") > score("Go to Folder Work"));
        assert!(score("Fit Width") > score("Go to Tag: Offworld"));
    }

    #[test]
    fn title_highlights_follow_the_prefix_search() {
        let title = "Attention Is All You Need";
        let ranges = word_prefix_ranges(title, &["att".into(), "need".into(), "u".into()]);
        let parts: Vec<&str> = ranges.into_iter().map(|range| &title[range]).collect();
        // "u" starts no word: "You" only contains it.
        assert_eq!(parts, ["Att", "Need"]);
    }

    #[test]
    fn matches_ignore_accents_as_the_library_search_does() {
        assert_eq!(
            matched("Go to Tag: Nhận dạng", "nhan dang"),
            ["Nhận", "dạng"]
        );
        assert_eq!(
            matched("Go to Tag: Đường đi", "tag duong"),
            ["Tag", "Đường"]
        );
        // One title with "ậ" as one character, one with marks after the "a".
        for title in [
            "Mô hình nhận dạng",
            "Mo\u{302} hi\u{300}nh nha\u{323}\u{302}n da\u{323}ng",
        ] {
            let parts = |query: &str| -> Vec<&str> {
                word_prefix_ranges(title, &plain_words(query))
                    .into_iter()
                    .map(|range| &title[range])
                    .collect()
            };
            let words: Vec<&str> = title.split(' ').collect();
            assert_eq!(parts("nhan DẠNG"), words[2..]);
            assert_eq!(parts("nha n"), [words[2].strip_suffix('n').unwrap()]);
        }
    }
}
