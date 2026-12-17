//! The dialogs of the paper menu: the form that edits a paper's details,
//! the question before a paper, a collection, or a tag is deleted, and the
//! name of a new collection or tag.

use std::cell::Cell;
use std::sync::Arc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use paper_engine::{Creator, CreatorRole, Engine, ItemDetail, MetadataPatch, PaperError};

use crate::theme::metrics;

/// Opens the form that edits the paper's title, authors, year, venue, and
/// DOI. Save, or Return in a field, writes the changed fields only.
pub fn edit(engine: Arc<Engine>, id: &str, window: &mut Window, cx: &mut App) {
    let detail = match engine.item_detail(id) {
        Ok(detail) => detail,
        Err(error) => {
            eprintln!("paper-app: cannot read the paper {id}: {error}");
            return;
        }
    };
    let editor = cx.new(|cx| PaperEditor::new(engine, detail, window, cx));
    let first_frame = Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if first_frame.replace(false) {
            editor.update(cx, |editor, cx| {
                editor.title.update(cx, |title, cx| title.focus(window, cx))
            });
        }
        let (save, ok) = (editor.clone(), editor.clone());
        dialog
            .title("Edit Paper Details")
            .w(metrics::EDIT_PAPER_WIDTH)
            .child(editor.clone())
            .on_ok(move |_, _, cx| ok.update(cx, |editor, cx| editor.save(cx)))
            .footer(footer("Save", ButtonVariant::Primary, move |window, cx| {
                if save.update(cx, |editor, cx| editor.save(cx)) {
                    window.close_dialog(cx);
                }
            }))
    });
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

/// Asks for the name of a new collection or tag. Add, or Return, passes the
/// name on; an empty name keeps the dialog open.
pub fn ask_name(
    title: &'static str,
    placeholder: &'static str,
    window: &mut Window,
    cx: &mut App,
    on_name: impl Fn(String, &mut Window, &mut App) + 'static,
) {
    let name = cx.new(|cx| InputState::new(window, cx).placeholder(placeholder));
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
            .w(metrics::NAME_DIALOG_WIDTH)
            .child(Input::new(&name))
            .on_ok(move |_, window, cx| submit(window, cx))
            .footer(footer("Add", ButtonVariant::Primary, move |window, cx| {
                if add(window, cx) {
                    window.close_dialog(cx);
                }
            }))
    });
}

/// Cancel, then the button that does the dialog's work, at the end.
fn footer(
    label: &'static str,
    variant: ButtonVariant,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .w_full()
        .flex()
        .items_center()
        .justify_end()
        .gap(metrics::GAP)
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

/// The edit form. It keeps the values it opened with, so Save writes only
/// what the user changed and a lookup's other fields stay as they were.
pub struct PaperEditor {
    engine: Arc<Engine>,
    id: String,
    creators: Vec<Creator>,
    before: Values,
    title: Entity<InputState>,
    authors: Entity<TextareaState>,
    year: Entity<InputState>,
    venue: Entity<InputState>,
    doi: Entity<InputState>,
    error: Option<SharedString>,
}

/// The text of each field.
#[derive(Clone, PartialEq)]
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
        detail: ItemDetail,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let fields = &detail.fields;
        let before = Values {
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
        };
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
            id: detail.id,
            creators: detail.fields.creators,
            before,
            title,
            authors,
            year,
            venue,
            doi,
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

    /// Saves the changed fields and returns whether the dialog may close. A
    /// field the engine refuses keeps the dialog open with the reason.
    fn save(&mut self, cx: &mut Context<Self>) -> bool {
        let now = self.values(cx);
        let result = patch(&self.before, &now, &self.creators).and_then(|patch| {
            if patch == MetadataPatch::default() {
                return Ok(());
            }
            self.engine
                .update_metadata(&self.id, &patch)
                .map_err(|error| message(&error))
        });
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

/// The engine's reason as a sentence for the form.
fn message(error: &PaperError) -> String {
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
        let theme = cx.theme();
        let (muted, danger) = (theme.muted_foreground, theme.danger);
        // A label beside its field, centered on the field's first line: as
        // tall as a medium input, and `offset` lower for a textarea, whose
        // first line sits below an input's center.
        let row = |label: &'static str, offset: Pixels, field: AnyElement| {
            div()
                .flex()
                .items_start()
                .gap(px(12.))
                .child(
                    div()
                        .flex_none()
                        .w(metrics::FORM_LABEL_WIDTH)
                        .h_8()
                        .mt(offset)
                        .flex()
                        .items_center()
                        .justify_end()
                        .text_size(px(13.))
                        .text_color(muted)
                        .child(label),
                )
                .child(div().flex_1().min_w_0().child(field))
        };
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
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
            .child(row(
                "Venue",
                px(0.),
                Input::new(&self.venue).into_any_element(),
            ))
            .child(row("DOI", px(0.), Input::new(&self.doi).into_any_element()))
            .when_some(self.error.clone(), |form, error| {
                form.child(
                    div()
                        .pl(metrics::FORM_LABEL_WIDTH + px(12.))
                        .text_size(px(12.))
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
