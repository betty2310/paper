//! The dialogs of the paper menu: the form that edits a paper's details or
//! adds a document, the DOI to look a paper up by, the question before a
//! paper, a collection, or a tag is deleted, and the name of a paper, a new
//! collection, or a new tag.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use paper_engine::{
    Creator, CreatorRole, Engine, Identifier, ItemDetail, ItemFields, ItemKind, LookupStatus,
    MetadataPatch, PaperError,
};

use crate::theme::{TypeScale as _, metrics};

/// Opens the form that edits the paper's title, authors, year, venue, and
/// DOI. Save, or Return in a field, writes the changed fields only. A DOI
/// given to a paper Paper could not identify calls `look_up_again`.
pub fn edit(
    engine: Arc<Engine>,
    id: &str,
    window: &mut Window,
    cx: &mut App,
    look_up_again: impl Fn(&mut Window, &mut App) + 'static,
) {
    let detail = match engine.item_detail(id) {
        Ok(detail) => detail,
        Err(error) => {
            eprintln!("paper-app: cannot read the paper {id}: {error}");
            return;
        }
    };
    let editor = cx.new(|cx| PaperEditor::new(engine, Some(detail), window, cx));
    let saved = move |saved: Saved, window: &mut Window, cx: &mut App| {
        if let Saved::Edited { doi_added: true } = saved {
            look_up_again(window, cx);
        }
    };
    open_form(
        editor,
        "Edit Paper Details",
        "Save",
        None,
        saved,
        window,
        cx,
    );
}

/// Opens the form for a document: any PDF the user keeps, with no DOI, so
/// Paper never looks it up. Picking its PDF names it after the PDF's title
/// or file name. Add passes the new paper's id and the PDF, if
/// any, to `on_added`.
pub fn new_paper(
    engine: Arc<Engine>,
    window: &mut Window,
    cx: &mut App,
    on_added: impl Fn(String, Option<PathBuf>, &mut Window, &mut App) + 'static,
) {
    let editor = cx.new(|cx| PaperEditor::new(engine, None, window, cx));
    let saved = move |saved: Saved, window: &mut Window, cx: &mut App| {
        if let Saved::Created { id, pdf } = saved {
            on_added(id, pdf, window, cx);
        }
    };
    let note = Some("Only the title is required.");
    open_form(editor, "New Document", "Add", note, saved, window, cx);
}

/// The editor in a dialog. Save, or Return in a field, saves and closes it;
/// a field the engine refuses keeps it open with the reason.
fn open_form(
    editor: Entity<PaperEditor>,
    title: &'static str,
    ok: &'static str,
    note: Option<&'static str>,
    saved: impl Fn(Saved, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let saved = Rc::new(saved);
    let first_frame = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if first_frame.replace(false) {
            editor.update(cx, |editor, cx| {
                editor.title.update(cx, |title, cx| title.focus(window, cx))
            });
        }
        let save = {
            let (editor, saved) = (editor.clone(), saved.clone());
            move |window: &mut Window, cx: &mut App| {
                let Some(result) = editor.update(cx, |editor, cx| editor.save(cx)) else {
                    return false;
                };
                saved(result, window, cx);
                true
            }
        };
        let button = save.clone();
        dialog
            .title(title)
            .w(metrics::EDIT_PAPER_WIDTH)
            .child(editor.clone())
            .on_ok(move |_, window, cx| save(window, cx))
            .footer(footer(
                ok,
                ButtonVariant::Primary,
                note,
                cx,
                move |window, cx| {
                    if button(window, cx) {
                        window.close_dialog(cx);
                    }
                },
            ))
    });
}

/// Asks for the DOI or arXiv ID of a paper, writes it into the paper, and
/// calls `on_saved` to look the paper up by it. Return, or Look Up, saves;
/// text that is not an identifier, or the DOI of another paper, keeps the
/// dialog open with the reason.
pub fn ask_doi(
    engine: Arc<Engine>,
    id: String,
    window: &mut Window,
    cx: &mut App,
    on_saved: impl Fn(&mut Window, &mut App) + 'static,
) {
    let doi = engine
        .item_detail(&id)
        .ok()
        .and_then(|detail| detail.fields.doi);
    let title = if doi.is_some() {
        "Change DOI"
    } else {
        "Add DOI"
    };
    let form = cx.new(|cx| DoiForm::new(engine, id, doi, window, cx));
    let on_saved = Rc::new(on_saved);
    let first_frame = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if first_frame.replace(false) {
            form.update(cx, |form, cx| {
                form.input.update(cx, |input, cx| input.focus(window, cx))
            });
        }
        let save = {
            let (form, on_saved) = (form.clone(), on_saved.clone());
            move |window: &mut Window, cx: &mut App| {
                if !form.update(cx, |form, cx| form.save(cx)) {
                    return false;
                }
                on_saved(window, cx);
                true
            }
        };
        let button = save.clone();
        dialog
            .title(title)
            .w(metrics::NAME_DIALOG_WIDTH)
            .child(form.clone())
            .on_ok(move |_, window, cx| save(window, cx))
            .footer(footer(
                "Look Up",
                ButtonVariant::Primary,
                None,
                cx,
                move |window, cx| {
                    if button(window, cx) {
                        window.close_dialog(cx);
                    }
                },
            ))
    });
}

/// The field of the Add DOI dialog, and why the last try failed.
struct DoiForm {
    engine: Arc<Engine>,
    id: String,
    input: Entity<InputState>,
    error: Option<SharedString>,
}

impl DoiForm {
    fn new(
        engine: Arc<Engine>,
        id: String,
        doi: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("DOI, doi.org link, or arXiv ID")
                .default_value(doi.unwrap_or_default())
        });
        Self {
            engine,
            id,
            input,
            error: None,
        }
    }

    /// Writes the identifier into the paper and returns whether the dialog
    /// may close.
    fn save(&mut self, cx: &mut Context<Self>) -> bool {
        let text = self.input.read(cx).value().to_string();
        let result = match Identifier::parse(&text) {
            None => Err("Type a DOI, a doi.org link, or an arXiv ID.".to_string()),
            Some(identifier) => {
                let patch = MetadataPatch {
                    doi: Some(identifier.doi()),
                    arxiv_id: identifier.arxiv_id(),
                    ..MetadataPatch::default()
                };
                self.engine
                    .update_metadata(&self.id, &patch)
                    .map_err(|error| message(&error))
            }
        };
        match result {
            Ok(()) => true,
            Err(error) => {
                self.error = Some(error.into());
                cx.notify();
                false
            }
        }
    }
}

impl Render for DoiForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let (text, color) = match &self.error {
            Some(error) => (error.clone(), theme.danger),
            None => (
                "Paper looks the paper up by it and replaces its details with what it finds."
                    .into(),
                theme.muted_foreground,
            ),
        };
        div()
            .flex()
            .flex_col()
            .gap(metrics::GAP)
            .pt(metrics::TIGHT)
            .child(Input::new(&self.input))
            .child(div().text_small().text_color(color).child(text))
    }
}

/// Asks before a paper, a collection, or a tag named `name` goes away. The
/// app has no way to bring it back, so Delete is the red button and Cancel
/// is one Escape away. `description` says what else goes and what stays.
pub fn confirm_delete(
    name: &str,
    description: impl Into<SharedString>,
    window: &mut Window,
    cx: &mut App,
    on_delete: impl Fn(&mut Window, &mut App) + 'static,
) {
    let title = SharedString::from(format!("Delete \u{201c}{name}\u{201d}?"));
    let description = description.into();
    let on_delete = std::rc::Rc::new(on_delete);
    window.open_alert_dialog(cx, move |alert, _, _| {
        let on_delete = on_delete.clone();
        alert
            .confirm()
            .width(metrics::CONFIRM_WIDTH)
            .text_prose()
            .title(title.clone())
            .description(description.clone())
            .ok_text("Delete")
            .ok_variant(ButtonVariant::Danger)
            .on_ok(move |_, window, cx| {
                on_delete(window, cx);
                true
            })
    });
}

/// Asks before a change the user should see first, such as merging
/// papers. `ok` is the primary button; Cancel is one Escape away.
pub fn confirm(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    ok: &'static str,
    window: &mut Window,
    cx: &mut App,
    on_ok: impl Fn(&mut Window, &mut App) + 'static,
) {
    let (title, description) = (title.into(), description.into());
    let on_ok = std::rc::Rc::new(on_ok);
    window.open_alert_dialog(cx, move |alert, _, _| {
        let on_ok = on_ok.clone();
        alert
            .confirm()
            .width(metrics::CONFIRM_WIDTH)
            .text_prose()
            .title(title.clone())
            .description(description.clone())
            .ok_text(ok)
            .on_ok(move |_, window, cx| {
                on_ok(window, cx);
                true
            })
    });
}

/// Asks for the name of a new collection or tag. Add, or Return, passes the
/// name on; an empty name keeps the dialog open.
pub fn ask_name(
    title: &'static str,
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut App,
    on_name: impl Fn(String, &mut Window, &mut App) + 'static,
) {
    let field = TextDialog {
        title,
        placeholder,
        value: String::new(),
        ok: "Add",
        width: metrics::NAME_DIALOG_WIDTH,
    };
    ask_text(field, window, cx, on_name);
}

/// Asks for the item's new title, such as a better one for a document
/// named after its file. Rename, or Return, writes it.
pub fn rename(engine: Arc<Engine>, id: String, window: &mut Window, cx: &mut App) {
    let Ok(detail) = engine.item_detail(&id) else {
        return;
    };
    let title = if detail.fields.kind == Some(ItemKind::Document) {
        "Rename Document"
    } else {
        "Rename Paper"
    };
    let current = detail.fields.title;
    let field = TextDialog {
        title,
        placeholder: "Title",
        value: current.clone(),
        ok: "Rename",
        // As wide as the paper form, so a paper's title fits.
        width: metrics::EDIT_PAPER_WIDTH,
    };
    ask_text(field, window, cx, move |name, window, cx| {
        if name == current {
            return;
        }
        let patch = MetadataPatch {
            title: Some(name),
            ..MetadataPatch::default()
        };
        if let Err(error) = engine.update_metadata(&id, &patch) {
            window.push_notification(
                gpui_kit::component::notification::Notification::error(message(&error))
                    .title("Cannot rename the paper"),
                cx,
            );
        }
    });
}

/// A dialog with one text field.
struct TextDialog {
    title: &'static str,
    placeholder: &'static str,
    /// The text the field starts with.
    value: String,
    /// The label of the button that passes the text on.
    ok: &'static str,
    width: Pixels,
}

/// Shows the dialog. Its button, or Return, passes the trimmed text on;
/// empty text keeps the dialog open.
fn ask_text(
    field: TextDialog,
    window: &mut Window,
    cx: &mut App,
    on_name: impl Fn(String, &mut Window, &mut App) + 'static,
) {
    let TextDialog {
        title,
        placeholder,
        value,
        ok,
        width,
    } = field;
    let name = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(placeholder)
            .default_value(value)
    });
    let on_name = std::rc::Rc::new(on_name);
    let first_frame = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if first_frame.replace(false) {
            name.update(cx, |name, cx| name.focus(window, cx));
        }
        let submit = {
            let (name, on_name) = (name.clone(), on_name.clone());
            move |window: &mut Window, cx: &mut App| {
                let typed = name.read(cx).value().trim().to_string();
                if typed.is_empty() {
                    return false;
                }
                on_name(typed, window, cx);
                true
            }
        };
        let add = submit.clone();
        dialog
            .title(title)
            .w(width)
            .child(div().pt(metrics::TIGHT).child(Input::new(&name)))
            .on_ok(move |_, window, cx| submit(window, cx))
            .footer(footer(
                ok,
                ButtonVariant::Primary,
                None,
                cx,
                move |window, cx| {
                    if add(window, cx) {
                        window.close_dialog(cx);
                    }
                },
            ))
    });
}

/// Cancel, then the button that does the dialog's work, at the end. A
/// `note` sits at the start.
fn footer(
    label: &'static str,
    variant: ButtonVariant,
    note: Option<&'static str>,
    cx: &App,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    div()
        .w_full()
        .flex()
        .items_center()
        .gap(metrics::GAP)
        .child(div().flex_1().min_w_0().when_some(note, |row, note| {
            row.text_small().text_color(muted).child(note)
        }))
        .child(
            Button::new("dialog-cancel")
                .label("Cancel")
                .on_click(|_, window, cx| window.close_dialog(cx)),
        )
        .child(
            Button::new("dialog-ok")
                .label(label)
                .with_variant(variant)
                .on_click(move |_, window, cx| on_click(window, cx)),
        )
}

/// The paper form: it edits a paper's details, or with no paper it adds a
/// new one. It keeps the values it opened with, so Save writes only what
/// the user changed and a lookup's other fields stay as they were.
pub struct PaperEditor {
    engine: Arc<Engine>,
    /// The paper it edits, or `None` for a new paper.
    id: Option<String>,
    creators: Vec<Creator>,
    /// Whether Paper could not identify the paper, or it is a document,
    /// so a DOI the user gives it is worth a lookup.
    unidentified: bool,
    before: Values,
    title: Entity<InputState>,
    authors: Entity<TextareaState>,
    year: Entity<InputState>,
    venue: Entity<InputState>,
    doi: Entity<InputState>,
    /// The PDF picked for a new paper.
    pdf: Option<PathBuf>,
    /// The title that PDF gave the form, so a later PDF may replace it but
    /// not one the user typed.
    pdf_title: Option<String>,
    error: Option<SharedString>,
}

/// What Save did.
pub enum Saved {
    Edited {
        /// A document, or a paper Paper could not identify, got a DOI.
        doi_added: bool,
    },
    Created {
        id: String,
        pdf: Option<PathBuf>,
    },
}

/// The text of each field.
#[derive(Clone, Default, PartialEq)]
struct Values {
    title: String,
    authors: String,
    year: String,
    venue: String,
    doi: String,
}

impl PaperEditor {
    fn new(
        engine: Arc<Engine>,
        detail: Option<ItemDetail>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let before = detail.as_ref().map_or_else(Values::default, |detail| {
            let fields = &detail.fields;
            Values {
                title: fields.title.clone(),
                authors: fields
                    .creators
                    .iter()
                    .map(Creator::display_name)
                    .filter(|name| !name.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n"),
                year: fields.year.map(|year| year.to_string()).unwrap_or_default(),
                venue: fields
                    .container_title
                    .clone()
                    .or_else(|| fields.container_short.clone())
                    .unwrap_or_default(),
                doi: fields.doi.clone().unwrap_or_default(),
            }
        });
        let mut field = |value: &str, placeholder: &'static str| {
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder)
                    .default_value(value.to_string())
            })
        };
        let title = field(&before.title, "Title");
        let year = field(&before.year, "2017");
        let venue = field(&before.venue, "Journal or conference");
        let doi = field(&before.doi, "10.1000/xyz123");
        let authors = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 6)
                .placeholder("One author per line")
                .default_value(before.authors.clone())
        });
        Self {
            engine,
            unidentified: detail.as_ref().is_some_and(|detail| {
                detail.lookup_status == LookupStatus::Failed
                    || detail.fields.kind == Some(ItemKind::Document)
            }),
            id: detail.as_ref().map(|detail| detail.id.clone()),
            creators: detail
                .map(|detail| detail.fields.creators)
                .unwrap_or_default(),
            before,
            title,
            authors,
            year,
            venue,
            doi,
            pdf: None,
            pdf_title: None,
            error: None,
        }
    }

    fn values(&self, cx: &App) -> Values {
        let text = |state: &Entity<InputState>| state.read(cx).value().trim().to_string();
        Values {
            title: text(&self.title),
            authors: self.authors.read(cx).value().trim().to_string(),
            year: text(&self.year),
            venue: text(&self.venue),
            doi: text(&self.doi),
        }
    }

    /// Saves the form. `None` keeps the dialog open with the reason, such
    /// as a field the engine refuses.
    fn save(&mut self, cx: &mut Context<Self>) -> Option<Saved> {
        let now = self.values(cx);
        let result = match &self.id {
            Some(id) => patch(&self.before, &now, &self.creators).and_then(|patch| {
                if patch != MetadataPatch::default() {
                    self.engine
                        .update_metadata(id, &patch)
                        .map_err(|error| message(&error))?;
                }
                Ok(Saved::Edited {
                    doi_added: self.unidentified
                        && patch.doi.as_deref().is_some_and(|doi| !doi.is_empty()),
                })
            }),
            None => fields(&now).and_then(|fields| {
                let row = self
                    .engine
                    .create_item(&fields)
                    .map_err(|error| message(&error))?;
                Ok(Saved::Created {
                    id: row.id,
                    pdf: self.pdf.clone(),
                })
            }),
        };
        match result {
            Ok(saved) => Some(saved),
            Err(error) => {
                self.error = Some(error.into());
                cx.notify();
                None
            }
        }
    }

    /// Asks for the new paper's PDF.
    fn choose_pdf(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = chosen.await
                && let Some(path) = paths.into_iter().next()
            {
                _ = this.update_in(cx, |this, window, cx| this.use_pdf(path, window, cx));
            }
        })
        .detach();
    }

    /// Takes the PDF for the new document. An empty title, or one the
    /// last PDF gave, becomes this PDF's title or file name.
    fn use_pdf(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let typed = self.title.read(cx).value().trim().to_string();
        let named_by_pdf = typed.is_empty() || Some(&typed) == self.pdf_title.as_ref();
        self.pdf = Some(path.clone());
        cx.notify();
        if !named_by_pdf {
            return;
        }
        let read = cx
            .background_executor()
            .spawn(async move { paper_engine::pdf_title(&path) });
        cx.spawn_in(window, async move |this, cx| {
            let name = read.await;
            _ = this.update_in(cx, |this, window, cx| {
                this.title
                    .update(cx, |title, cx| title.set_value(name.clone(), window, cx));
                this.pdf_title = Some(name);
            });
        })
        .detach();
    }

    /// The new paper's PDF: its file name, or a word that it can come
    /// later, and the buttons to pick or drop it. A PDF dropped on the row
    /// is picked too.
    fn pdf_row(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let (muted, accent, drop) = (
            theme.muted_foreground,
            theme.primary,
            theme.primary.opacity(0.08),
        );
        let name = self
            .pdf
            .as_ref()
            .and_then(|path| path.file_name())
            .map(|name| SharedString::from(name.to_string_lossy().into_owned()));
        div()
            .id("new-paper-pdf")
            .h_8()
            .flex()
            .items_center()
            .gap(metrics::GAP)
            .rounded(metrics::RADIUS)
            .drag_over::<ExternalPaths>(move |row, _, _, _| row.bg(drop))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                if let Some(path) = paths
                    .paths()
                    .iter()
                    .find(|path| crate::open_files::is_pdf(path))
                {
                    this.use_pdf(path.clone(), window, cx);
                }
            }))
            .child(
                Icon::new(Lucide::FileText)
                    .small()
                    .text_color(if name.is_some() { accent } else { muted }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_body()
                    .when(name.is_none(), |text| text.text_color(muted))
                    .child(
                        name.clone()
                            .unwrap_or_else(|| "No PDF yet. You can attach one later.".into()),
                    ),
            )
            .when(name.is_some(), |row| {
                row.child(
                    Button::new("new-paper-remove-pdf")
                        .label("Remove")
                        .small()
                        .ghost()
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.pdf = None;
                            cx.notify();
                        })),
                )
            })
            .child(
                Button::new("new-paper-choose-pdf")
                    .label(if name.is_some() {
                        "Change\u{2026}"
                    } else {
                        "Choose\u{2026}"
                    })
                    .small()
                    .on_click(cx.listener(|this, _, window, cx| this.choose_pdf(window, cx))),
            )
            .into_any_element()
    }
}

/// A new document's fields, or what is wrong with one of them.
fn fields(values: &Values) -> Result<ItemFields, String> {
    if values.title.is_empty() {
        return Err("A paper needs a title.".into());
    }
    let year = match values.year.as_str() {
        "" => None,
        year => match year.parse::<i32>() {
            Ok(year) if (1000..=9999).contains(&year) => Some(year),
            _ => return Err("Type the year as four digits, such as 2017.".into()),
        },
    };
    let optional = |text: &str| (!text.is_empty()).then(|| text.to_string());
    Ok(ItemFields {
        kind: Some(ItemKind::Document),
        title: values.title.clone(),
        creators: parse_authors(&values.authors, &[]),
        year,
        container_title: optional(&values.venue),
        ..ItemFields::default()
    })
}

/// The fields that changed from `before` to `now`, or what is wrong with
/// one of them.
fn patch(before: &Values, now: &Values, creators: &[Creator]) -> Result<MetadataPatch, String> {
    let mut patch = MetadataPatch::default();
    if now.title.is_empty() {
        return Err("A paper needs a title.".into());
    }
    if now.title != before.title {
        patch.title = Some(now.title.clone());
    }
    if now.authors != before.authors {
        patch.creators = Some(parse_authors(&now.authors, creators));
    }
    if now.year != before.year {
        match now.year.parse::<i32>() {
            Ok(year) if (1000..=9999).contains(&year) => patch.year = Some(year),
            _ => return Err("Type the year as four digits, such as 2017.".into()),
        }
    }
    if now.venue != before.venue {
        patch.container_title = Some(now.venue.clone());
        // Cards show the short name first, so the old one would hide the
        // venue the user typed.
        patch.container_short = Some(String::new());
    }
    if now.doi != before.doi {
        // An empty DOI removes it.
        patch.doi = Some(now.doi.clone());
    }
    Ok(patch)
}

/// The authors, one per line. A line that names an author as before keeps
/// that author, with its ORCID and role. A new line is "Given Family", or
/// "Family, Given" for a family name of more than one word.
fn parse_authors(text: &str, before: &[Creator]) -> Vec<Creator> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(|line| {
            if let Some(kept) = before.iter().find(|creator| creator.display_name() == line) {
                return kept.clone();
            }
            let (given, family) = match line.split_once(',') {
                Some((family, given)) => (given.trim(), family.trim()),
                None => match line.rsplit_once(char::is_whitespace) {
                    Some((given, family)) => (given.trim(), family),
                    None => ("", line),
                },
            };
            Creator {
                role: Some(CreatorRole::Author),
                family: Some(family.to_string()),
                given: (!given.is_empty()).then(|| given.to_string()),
                ..Creator::default()
            }
        })
        .collect()
}

/// The engine's reason as a sentence for a form or a toast.
pub fn message(error: &PaperError) -> String {
    match error {
        PaperError::InvalidIdentifier { text } => {
            format!("\u{201c}{text}\u{201d} is not a DOI.")
        }
        PaperError::Duplicate { .. } => "Another paper in the library has this DOI.".into(),
        error => {
            let text = error.to_string();
            let mut chars = text.chars();
            chars.next().map_or_else(String::new, |first| {
                format!(
                    "{}{}.",
                    first.to_uppercase(),
                    chars.as_str().trim_end_matches('.')
                )
            })
        }
    }
}

impl Render for PaperEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pdf_row = self.pdf_row(cx);
        let theme = cx.theme();
        let (muted, danger) = (theme.muted_foreground, theme.danger);
        // A label beside its field, centered on the field's first line: as
        // tall as a medium input, and `offset` lower for a textarea, whose
        // first line sits below an input's center.
        let row = |label: &'static str, offset: Pixels, field: AnyElement| {
            div()
                .flex()
                .items_start()
                .gap(metrics::INSET)
                .child(
                    div()
                        .flex_none()
                        .w(metrics::FORM_LABEL_WIDTH)
                        .h_8()
                        .mt(offset)
                        .flex()
                        .items_center()
                        .justify_end()
                        .text_body()
                        // The line height of the field beside it.
                        .line_height(rems(1.25))
                        .text_color(muted)
                        .child(label),
                )
                .child(div().flex_1().min_w_0().child(field))
        };
        div()
            .flex()
            .flex_col()
            .gap(metrics::GAP)
            // Over the title's own gap.
            .pt(metrics::TIGHT)
            // A document starts from its PDF, which names it.
            .when(self.id.is_none(), |form| {
                form.child(row("PDF", px(0.), pdf_row))
            })
            .child(row(
                "Title",
                px(0.),
                Input::new(&self.title).into_any_element(),
            ))
            .child(row(
                "Authors",
                metrics::TEXTAREA_LINE_OFFSET,
                Textarea::new(&self.authors).into_any_element(),
            ))
            .child(row(
                "Year",
                px(0.),
                div()
                    .w(metrics::YEAR_FIELD_WIDTH)
                    .child(Input::new(&self.year))
                    .into_any_element(),
            ))
            // A journal or conference belongs to a paper, not to any PDF.
            .when(self.id.is_some(), |form| {
                form.child(row(
                    "Venue",
                    px(0.),
                    Input::new(&self.venue).into_any_element(),
                ))
            })
            // A paper with a DOI is added by it, which looks it up.
            .when(self.id.is_some(), |form| {
                form.child(row("DOI", px(0.), Input::new(&self.doi).into_any_element()))
            })
            .when_some(self.error.clone(), |form, error| {
                form.child(
                    div()
                        .pl(metrics::FORM_LABEL_WIDTH + metrics::INSET)
                        .text_small()
                        .text_color(danger)
                        .child(error),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's `test` macro would hide the standard one.
    use super::{Values, parse_authors, patch};
    use paper_engine::{Creator, MetadataPatch};

    fn values(authors: &str, year: &str) -> Values {
        Values {
            title: "Attention Is All You Need".into(),
            authors: authors.into(),
            year: year.into(),
            venue: "NeurIPS".into(),
            doi: String::new(),
        }
    }

    #[test]
    fn only_changed_fields_are_written() {
        let before = values("Ashish Vaswani", "2017");
        assert_eq!(patch(&before, &before, &[]), Ok(MetadataPatch::default()));
        let mut now = before.clone();
        now.year = "2018".into();
        now.venue = "NIPS".into();
        let changed = patch(&before, &now, &[]).unwrap();
        assert_eq!(changed.year, Some(2018));
        assert_eq!(changed.container_title.as_deref(), Some("NIPS"));
        assert_eq!(changed.container_short.as_deref(), Some(""));
        assert_eq!(
            (changed.title, changed.creators, changed.doi),
            (None, None, None)
        );
        now.year = "17".into();
        assert!(patch(&before, &now, &[]).is_err());
        now.year = String::new();
        assert!(
            patch(&before, &now, &[]).is_err(),
            "the engine cannot clear a year"
        );
    }

    #[test]
    fn authors_keep_their_orcid_and_read_both_name_orders() {
        let vaswani = Creator {
            orcid: Some("0000-0002-1825-0097".into()),
            ..Creator::person("Ashish", "Vaswani")
        };
        let authors = parse_authors(
            "Ashish Vaswani\n\n  van der Berg, Jan Willem \nNoam Shazeer\nPlato",
            std::slice::from_ref(&vaswani),
        );
        assert_eq!(authors[0], vaswani);
        let names: Vec<(Option<&str>, Option<&str>)> = authors[1..]
            .iter()
            .map(|author| (author.given.as_deref(), author.family.as_deref()))
            .collect();
        assert_eq!(
            names,
            [
                (Some("Jan Willem"), Some("van der Berg")),
                (Some("Noam"), Some("Shazeer")),
                (None, Some("Plato")),
            ]
        );
    }
}
