//! Works the user has not added yet: a DOI printed in a PDF, a cited work,
//! or a work related to one. [`Works`] keeps one preview per DOI for the
//! whole app, read on demand from the engine (OpenAlex, else Crossref), and
//! adds works to the library. [`card`] draws a preview: the reader shows it
//! in a popover, the References panel inline, and the inspector lists the
//! related works of the selected paper.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable as _, IconName, Selectable as _, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use paper_engine::{Engine, Identifier, PaperError, Reference, ReferenceSource, WorkPreview};

use crate::theme::{TypeScale as _, metrics};

/// Authors named before "et al.".
const MAX_AUTHORS: usize = 3;
/// Lines of the abstract and of the printed entry in a card.
const ABSTRACT_LINES: usize = 4;
const ENTRY_LINES: usize = 3;
/// Related works listed in a card and in the inspector.
pub const MAX_RELATED_ROWS: usize = 6;
/// The most lines of a related work's title.
const RELATED_TITLE_LINES: usize = 3;
const SCHOLAR: &str = "https://scholar.google.com/scholar?q=";

/// A preview as it loads.
#[derive(Clone)]
pub enum Preview {
    Loading,
    Ready(Arc<WorkPreview>),
    /// No source knows the work, or the network failed.
    Failed(SharedString),
}

#[derive(Clone)]
pub enum Related {
    Loading,
    Ready(Arc<Vec<WorkPreview>>),
    Failed,
}

/// Asks the workspace to open a library item: its PDF in a tab, or the
/// paper in the library when it has none.
pub struct OpenItem(pub String);

pub struct Works {
    engine: Arc<Engine>,
    /// By DOI (an arXiv ID's DataCite DOI too).
    previews: HashMap<String, Preview>,
    /// By the DOI of the work they relate to.
    related: HashMap<String, Related>,
    /// DOIs being added to the library.
    adding: HashSet<String>,
    /// Library items added from a card since the app started, by DOI, so
    /// every card and list knows at once.
    added: HashMap<String, String>,
}

impl EventEmitter<OpenItem> for Works {}

struct WorksGlobal(Entity<Works>);

impl Global for WorksGlobal {}

pub fn init(engine: Arc<Engine>, cx: &mut App) {
    let works = cx.new(|_| Works {
        engine,
        previews: HashMap::new(),
        related: HashMap::new(),
        adding: HashSet::new(),
        added: HashMap::new(),
    });
    cx.set_global(WorksGlobal(works));
}

/// The app's one `Works`.
pub fn works(cx: &App) -> Entity<Works> {
    cx.global::<WorksGlobal>().0.clone()
}

impl Works {
    /// The preview of `identifier`. Starts reading it the first time.
    pub fn preview(&mut self, identifier: &Identifier, cx: &mut Context<Self>) -> Preview {
        let doi = identifier.doi();
        if let Some(preview) = self.previews.get(&doi) {
            return preview.clone();
        }
        self.previews.insert(doi.clone(), Preview::Loading);
        let engine = self.engine.clone();
        let text = identifier.to_string();
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move { engine.preview_work(&text).await })
                .await;
            this.update(cx, |works, cx| {
                let preview = match found {
                    Ok(preview) => Preview::Ready(Arc::new(preview)),
                    Err(PaperError::NotFound { .. }) => {
                        Preview::Failed("No source knows this work.".into())
                    }
                    Err(error) => {
                        eprintln!("paper-app: no preview for {doi}: {error}");
                        Preview::Failed("Cannot reach OpenAlex or Crossref.".into())
                    }
                };
                works.previews.insert(doi, preview);
                cx.notify();
            })
            .ok();
        })
        .detach();
        Preview::Loading
    }

    /// The works related to `preview`. Starts reading them the first time.
    pub fn related(&mut self, preview: &WorkPreview, cx: &mut Context<Self>) -> Related {
        let Some(doi) = preview.doi.clone() else {
            return Related::Ready(Arc::default());
        };
        if let Some(related) = self.related.get(&doi) {
            return related.clone();
        }
        if preview.related.is_empty() {
            return Related::Ready(Arc::default());
        }
        self.related.insert(doi.clone(), Related::Loading);
        let (engine, ids) = (self.engine.clone(), preview.related.clone());
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move { engine.related_works(&ids).await })
                .await;
            this.update(cx, |works, cx| {
                let related = match found {
                    Ok(found) => {
                        // A related work's preview is already in hand when
                        // the user opens it.
                        for work in &found {
                            if let Some(doi) = &work.doi {
                                works
                                    .previews
                                    .entry(doi.clone())
                                    .or_insert_with(|| Preview::Ready(Arc::new(work.clone())));
                            }
                        }
                        Related::Ready(Arc::new(found))
                    }
                    Err(error) => {
                        eprintln!("paper-app: no related works for {doi}: {error}");
                        Related::Failed
                    }
                };
                works.related.insert(doi, related);
                cx.notify();
            })
            .ok();
        })
        .detach();
        Related::Loading
    }

    /// The library item with this DOI, as the preview said or as added since.
    pub fn item_id(&self, work: &WorkPreview) -> Option<String> {
        let doi = work.doi.as_ref()?;
        self.added.get(doi).cloned().or(work.item_id.clone())
    }

    /// The library item added from a card for this work, if any.
    pub fn added_item(&self, identifier: &Identifier) -> Option<&String> {
        self.added.get(&identifier.doi())
    }

    pub fn is_adding(&self, identifier: &Identifier) -> bool {
        self.adding.contains(&identifier.doi())
    }

    /// Adds the work by its DOI or arXiv ID. The library shows it at once;
    /// the lookup goes on in the engine. The task gives the library item
    /// once the lookup ends, also when the work was in the library already.
    pub fn add(&mut self, identifier: Identifier, cx: &mut Context<Self>) -> Task<Option<String>> {
        let doi = identifier.doi();
        if !self.adding.insert(doi.clone()) {
            return Task::ready(None);
        }
        cx.notify();
        let engine = self.engine.clone();
        cx.spawn(async move |this, cx| {
            let text = identifier.to_string();
            let added = cx
                .background_executor()
                .spawn(async move { engine.add_by_identifier(&text).await })
                .await;
            this.update(cx, |works, cx| {
                works.adding.remove(&doi);
                // A failed lookup still leaves the item, for Retry.
                let item = match added {
                    Ok(row) => Some(row.id),
                    Err(
                        PaperError::Duplicate { item_id, .. }
                        | PaperError::MetadataNotFound { item_id, .. }
                        | PaperError::Lookup { item_id, .. },
                    ) => Some(item_id),
                    Err(error) => {
                        eprintln!("paper-app: cannot add {doi}: {error}");
                        None
                    }
                };
                if let Some(item) = &item {
                    works.added.insert(doi, item.clone());
                }
                cx.notify();
                item
            })
            .ok()
            .flatten()
        })
    }
}

/// What a card's own buttons ask of the view that shows it.
#[derive(Clone)]
pub enum CardAction {
    /// Show this work in the card, with Back to the one before.
    Show(Identifier),
    Back,
    ToggleRelated,
    /// Scroll the PDF to the reference's entry.
    Reveal,
}

pub type CardHandler = Rc<dyn Fn(CardAction, &mut Window, &mut App)>;

/// What a card shows.
pub struct Card<'a> {
    /// The entry of the paper's reference list, for a citation or a row of
    /// the References panel.
    pub reference: Option<&'a Reference>,
    /// Whether to print the entry's text; off over the entry itself.
    pub show_entry: bool,
    /// The work to preview: the reference's, or one the user opened from
    /// the related works.
    pub identifier: Option<Identifier>,
    pub can_back: bool,
    pub related_open: bool,
    /// A Crossref search for the entry is running.
    pub searching: bool,
    pub can_reveal: bool,
    /// Whether the action buttons show their text. A card in the narrow
    /// References panel shows their icons only.
    pub labels: bool,
}

/// The identifier a reference entry gives, if any.
pub fn reference_identifier(reference: &Reference) -> Option<Identifier> {
    match (&reference.doi, &reference.arxiv_id) {
        (Some(doi), _) => Some(Identifier::Doi(doi.clone())),
        (None, Some(arxiv)) => Some(Identifier::Arxiv(arxiv.clone())),
        (None, None) => None,
    }
}

/// The page a work opens in the browser: its arXiv page, which everyone can
/// read, or its DOI.
pub fn web_url(identifier: &Identifier) -> String {
    match identifier.arxiv_id() {
        Some(id) => format!("https://arxiv.org/abs/{id}"),
        None => format!("https://doi.org/{}", identifier.doi()),
    }
}

fn web_label(identifier: &Identifier) -> String {
    web_url(identifier)
        .trim_start_matches("https://")
        .to_string()
}

/// "A, B, C et al."
pub fn author_line(authors: &[String]) -> String {
    let mut line = authors
        .iter()
        .take(MAX_AUTHORS)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if authors.len() > MAX_AUTHORS {
        line.push_str(" et al.");
    }
    line
}

fn venue_line(work: &WorkPreview) -> String {
    [work.venue.clone(), work.year.map(|year| year.to_string())]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
}

fn scholar_url(query: &str) -> String {
    let mut url = SCHOLAR.to_string();
    for byte in query.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                url.push(byte as char)
            }
            b' ' => url.push('+'),
            _ => url.push_str(&format!("%{byte:02X}")),
        }
    }
    url
}

/// A preview card. `chrome` draws it as a floating popover; without it the
/// card fills its parent, as in the References panel.
pub fn card(card: Card, chrome: bool, on: CardHandler, cx: &mut App) -> Stateful<Div> {
    let works = works(cx);
    let preview = card
        .identifier
        .as_ref()
        .map(|identifier| works.update(cx, |works, cx| works.preview(identifier, cx)));
    let ready = match &preview {
        Some(Preview::Ready(work)) => Some(work.clone()),
        _ => None,
    };
    let related = match (&ready, card.related_open) {
        (Some(work), true) => Some(works.update(cx, |works, cx| works.related(work, cx))),
        _ => None,
    };
    let item_id = ready.as_ref().and_then(|work| works.read(cx).item_id(work));
    let adding = card
        .identifier
        .as_ref()
        .is_some_and(|identifier| works.read(cx).is_adding(identifier));
    let theme = cx.theme();
    let (foreground, muted, border, link, accent) = (
        theme.foreground,
        theme.muted_foreground,
        theme.border,
        theme.link,
        theme.primary,
    );
    let loading = matches!(preview, Some(Preview::Loading)) || card.searching;

    // The caption: what the card shows, and how far the work is cited.
    let caption = match (card.reference, &card.identifier) {
        _ if card.can_back => "Related Work".to_string(),
        (Some(reference), _) => match reference.number {
            Some(number) => format!("Reference {number}"),
            None => "Reference".to_string(),
        },
        (None, Some(identifier)) if identifier.arxiv_id().is_some() => "arXiv".to_string(),
        _ => "DOI".to_string(),
    };
    let cited_by = ready
        .as_ref()
        .and_then(|work| work.cited_by_count)
        .map(|count| format!("Cited by {}", thousands(count)));
    let source =
        card.reference
            .filter(|_| ready.is_none())
            .map(|reference| match reference.found_by {
                ReferenceSource::Deposited => "From the publisher's list",
                ReferenceSource::Printed => "Printed in the entry",
                ReferenceSource::OpenAlex => "Matched in OpenAlex",
                ReferenceSource::Search => "Matched by Crossref search",
                ReferenceSource::Unresolved if card.searching => "Looking up this reference…",
                ReferenceSource::Unresolved => "No link found",
            });
    let title = ready
        .as_ref()
        .map(|work| work.title.clone())
        .or_else(|| card.reference.and_then(|reference| reference.title.clone()));
    let failed = match &preview {
        Some(Preview::Failed(message)) => Some(message.clone()),
        _ => None,
    };
    let entry_text = card
        .reference
        .filter(|_| card.show_entry || ready.is_none())
        .map(|reference| reference.text.clone());

    // Where Open goes: the work's page, the entry's own link, or a search.
    let (open_label, open_url) = match (&card.identifier, card.reference) {
        (Some(identifier), _) if identifier.arxiv_id().is_some() => {
            ("Open on arXiv", web_url(identifier))
        }
        (Some(identifier), _) => ("Open DOI", web_url(identifier)),
        (None, Some(reference)) if reference.url.is_some() => {
            ("Open Link", reference.url.clone().unwrap_or_default())
        }
        (None, Some(reference)) => (
            "Search Scholar",
            scholar_url(
                reference
                    .title
                    .as_deref()
                    .unwrap_or(&reference.text.chars().take(300).collect::<String>()),
            ),
        ),
        (None, None) => ("Open", String::new()),
    };
    let link_label = card.identifier.as_ref().map(web_label);

    let caption_row = div()
        .flex()
        .items_center()
        .gap(metrics::TIGHT)
        .h(metrics::SMALL_LINE)
        .text_label()
        .text_color(muted)
        .when(card.can_back, |row| {
            let on = on.clone();
            row.child(
                Button::new("card-back")
                    .ghost()
                    .xsmall()
                    .icon(IconName::ChevronLeft)
                    .tooltip("Back")
                    .on_click(move |_, window, cx| on(CardAction::Back, window, cx)),
            )
        })
        .child(caption.clone())
        .child(div().flex_1())
        .when_some(cited_by, |row, cited| row.child(cited));

    let mut body = div()
        .id("work-card")
        .relative()
        .flex()
        .flex_col()
        .gap(metrics::GAP)
        .text_color(foreground)
        .child(caption_row);
    if let Some(title) = title {
        body = body.child(
            div()
                .font_family(crate::theme::title_font(cx))
                .text_title()
                .line_clamp(3)
                .text_ellipsis()
                .child(title),
        );
    } else if let Some(label) = link_label.clone().filter(|_| loading) {
        body = body.child(div().text_body().text_color(muted).child(label));
    }
    if let Some(work) = &ready {
        let authors = author_line(&work.authors);
        let venue = venue_line(work);
        body = body
            .when(!authors.is_empty(), |body| {
                body.child(div().text_small().truncate().child(authors))
            })
            .when(!venue.is_empty(), |body| {
                body.child(div().text_small().text_color(muted).truncate().child(venue))
            })
            .when_some(work.abstract_text.clone(), |body, text| {
                body.child(
                    div()
                        .text_small()
                        .line_clamp(ABSTRACT_LINES)
                        .text_ellipsis()
                        .child(text),
                )
            });
    }
    if let Some(text) = entry_text {
        body = body.child(
            div()
                .text_small()
                .text_color(muted)
                .line_clamp(if ready.is_some() { ENTRY_LINES } else { 6 })
                .text_ellipsis()
                .child(text),
        );
    }
    let status = failed
        .map(|message| message.to_string())
        .or(source.map(str::to_string))
        .or(loading.then(|| "Looking up this work…".to_string()))
        .or(link_label);
    if let Some(status) = status {
        body = body.child(
            div()
                .text_small()
                .text_color(muted.opacity(0.8))
                .truncate()
                .child(status),
        );
    }

    // The actions: open on the web, add or open in Paper, related works,
    // and copy the link.
    let labels = card.labels;
    let label = |button: Button, text: &'static str| {
        if labels { button.label(text) } else { button }
    };
    let mut actions = div()
        .flex()
        .items_center()
        .gap(metrics::HAIR)
        // The buttons' fills reach into the padding; their text lines up
        // with the text above.
        .ml(rems(-0.5))
        .mr(-metrics::TIGHT)
        .child(
            label(
                Button::new("card-open")
                    .ghost()
                    .small()
                    .icon(IconName::ExternalLink),
                open_label,
            )
            .text_color(link)
            .disabled(open_url.is_empty())
            .tooltip(open_label)
            .on_click(move |_, _, cx| cx.open_url(&open_url)),
        );
    if let Some(item) = item_id {
        let works = works.clone();
        actions = actions.child(
            label(
                Button::new("card-in-library")
                    .ghost()
                    .small()
                    .icon(IconName::BookOpen),
                "Open in Paper",
            )
            .tooltip("In your library. Open it in Paper.")
            .on_click(move |_, _, cx| works.update(cx, |_, cx| cx.emit(OpenItem(item.clone())))),
        );
    } else if let Some(identifier) = card.identifier.clone() {
        let works = works.clone();
        actions = actions.child(
            label(
                Button::new("card-add").ghost().small().icon(IconName::Plus),
                if adding {
                    "Adding…"
                } else {
                    "Add to Library"
                },
            )
            .loading(adding && !labels)
            .disabled(adding)
            .tooltip("Add to Library")
            .on_click(move |_, _, cx| {
                let identifier = identifier.clone();
                works.update(cx, |works, cx| works.add(identifier, cx).detach())
            }),
        );
    }
    let has_related = ready.as_ref().is_some_and(|work| !work.related.is_empty());
    if has_related {
        let on = on.clone();
        actions = actions.child(
            label(
                Button::new("card-related")
                    .ghost()
                    .small()
                    .icon(IconName::Search),
                "Related",
            )
            .selected(card.related_open)
            .tooltip("Works on the same subject")
            .on_click(move |_, window, cx| on(CardAction::ToggleRelated, window, cx)),
        );
    }
    actions = actions.child(div().flex_1());
    if card.can_reveal {
        let on = on.clone();
        actions = actions.child(
            Button::new("card-reveal")
                .ghost()
                .small()
                .icon(IconName::ArrowDown)
                .tooltip("Show the entry in the PDF")
                .on_click(move |_, window, cx| on(CardAction::Reveal, window, cx)),
        );
    }
    if let Some(identifier) = &card.identifier {
        let url = web_url(identifier);
        actions = actions.child(
            Button::new("card-copy")
                .ghost()
                .small()
                .icon(IconName::Copy)
                .tooltip("Copy the link")
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(url.clone()))
                }),
        );
    }
    body = body.child(div().h(px(1.)).bg(border)).child(actions);

    if let Some(related) = related {
        body = body.child(related_list(related, Some(on), cx));
    }

    let body = body.when(loading, |body| {
        // The loading line of `docs/UI.md`, across the card's top edge.
        body.child(
            div()
                .absolute()
                .top(if chrome { -metrics::INSET } else { px(0.) })
                .left(if chrome { -metrics::INSET } else { px(0.) })
                .right(if chrome { -metrics::INSET } else { px(0.) })
                .h(metrics::HAIR)
                .bg(accent),
        )
    });
    if !chrome {
        return body;
    }
    let theme = cx.theme();
    body.w(px(360.))
        .p(metrics::INSET)
        .rounded(metrics::CARD_RADIUS)
        .overflow_hidden()
        .bg(theme.popover)
        .border_1()
        .border_color(theme.border)
        .shadow_md()
        .role(Role::Dialog)
        .aria_label(caption)
}

/// The related works as rows: title, then authors and year. A row opens
/// the work in the card (with `on`) or in the browser. Each row ends with
/// an Add button, or with "In library" for a work the library has, which
/// opens it.
pub fn related_list(related: Related, on: Option<CardHandler>, cx: &mut App) -> AnyElement {
    let theme = cx.theme();
    let (muted, hover, success) = (theme.muted_foreground, theme.list_hover, theme.success);
    let works = works(cx);
    let list = match related {
        Related::Loading => {
            return div()
                .text_small()
                .text_color(muted)
                .child("Finding related works…")
                .into_any_element();
        }
        Related::Failed => {
            return div()
                .text_small()
                .text_color(muted)
                .child("Cannot reach OpenAlex.")
                .into_any_element();
        }
        Related::Ready(list) => list,
    };
    if list.is_empty() {
        return div()
            .text_small()
            .text_color(muted)
            .child("No related works.")
            .into_any_element();
    }
    let title_font = crate::theme::title_font(cx);
    let rows = list
        .iter()
        .take(MAX_RELATED_ROWS)
        .enumerate()
        .map(|(index, work)| {
            let identifier = work
                .doi
                .clone()
                .map(Identifier::Doi)
                .or(work.arxiv_id.clone().map(Identifier::Arxiv));
            let item = works.read(cx).item_id(work);
            let adding = identifier
                .as_ref()
                .is_some_and(|identifier| works.read(cx).is_adding(identifier));
            let meta = [
                work.authors.first().map(|first| {
                    if work.authors.len() > 1 {
                        format!("{first} et al.")
                    } else {
                        first.clone()
                    }
                }),
                work.year.map(|year| year.to_string()),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            let trailing = match (&item, identifier.clone()) {
                (Some(item), _) => {
                    let (works, item) = (works.clone(), item.clone());
                    Some(
                        div()
                            .id(("related-open", index))
                            .role(Role::Button)
                            .aria_label("In library. Open it.")
                            .flex_none()
                            .h(metrics::CHIP_HEIGHT)
                            .px(metrics::GAP)
                            .flex()
                            .items_center()
                            .rounded(metrics::RADIUS)
                            .bg(success.opacity(0.14))
                            .hover(|chip| chip.bg(success.opacity(0.24)))
                            .text_small()
                            .text_color(success)
                            .child("In library")
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                works.update(cx, |_, cx| cx.emit(OpenItem(item.clone())))
                            })
                            .into_any_element(),
                    )
                }
                (None, Some(identifier)) => {
                    let works = works.clone();
                    Some(
                        Button::new(("related-add", index))
                            .outline()
                            .xsmall()
                            .icon(IconName::Plus)
                            .label("Add")
                            .h(metrics::CHIP_HEIGHT)
                            .loading(adding)
                            .tooltip("Add to Library")
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                let identifier = identifier.clone();
                                works.update(cx, |works, cx| works.add(identifier, cx).detach())
                            })
                            .into_any_element(),
                    )
                }
                (None, None) => None,
            };
            let on = on.clone();
            div()
                .id(("related", index))
                .role(Role::Link)
                .aria_label(work.title.clone())
                .flex()
                .items_start()
                .gap(metrics::GAP)
                .px(metrics::GAP)
                .py(metrics::TIGHT)
                .mx(-metrics::GAP)
                .rounded(metrics::RADIUS)
                .cursor_pointer()
                .hover(|row| row.bg(hover))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(metrics::HAIR)
                        .child(
                            div()
                                .font_family(title_font.clone())
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_body()
                                .line_clamp(RELATED_TITLE_LINES)
                                .text_ellipsis()
                                .child(work.title.clone()),
                        )
                        .when(!meta.is_empty(), |text| {
                            text.child(div().text_small().text_color(muted).truncate().child(meta))
                        }),
                )
                .children(trailing)
                .when_some(identifier, |row, identifier| {
                    row.on_click(move |_, window, cx| match &on {
                        Some(on) => on(CardAction::Show(identifier.clone()), window, cx),
                        None => cx.open_url(&web_url(&identifier)),
                    })
                })
                .test_support()
        });
    div()
        .flex()
        .flex_col()
        .gap(metrics::HAIR)
        .children(rows)
        .into_any_element()
}

/// 114058 as "114,058".
fn thousands(count: u32) -> String {
    let digits = count.to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

#[cfg(test)]
mod tests {
    use paper_engine::Identifier;

    use super::{SCHOLAR, author_line, scholar_url, thousands, web_url};

    #[test]
    fn counts_and_author_lines_read_well() {
        assert_eq!(thousands(114058), "114,058");
        assert_eq!(thousands(999), "999");
        let names = |n: usize| (1..=n).map(|i| format!("A{i}")).collect::<Vec<_>>();
        assert_eq!(author_line(&names(3)), "A1, A2, A3");
        assert_eq!(author_line(&names(4)), "A1, A2, A3 et al.");
    }

    #[test]
    fn arxiv_works_open_on_arxiv_and_searches_are_encoded() {
        assert_eq!(
            web_url(&Identifier::Doi("10.48550/arxiv.1706.03762".into())),
            "https://arxiv.org/abs/1706.03762"
        );
        assert_eq!(
            web_url(&Identifier::Doi("10.1038/nature14539".into())),
            "https://doi.org/10.1038/nature14539"
        );
        assert_eq!(
            scholar_url("Deep & wide"),
            format!("{SCHOLAR}Deep+%26+wide")
        );
    }
}
