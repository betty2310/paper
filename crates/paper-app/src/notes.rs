//! The Notes view of a reader tab's sidebar: the paper's one Markdown note,
//! the same text the engine keeps for it and the Swift app edited. The view
//! shows the note as plain text to edit, or rendered. The note saves itself
//! after a pause in typing, and at once when the tab changes or closes.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::component::text::{TaskToggleEvent, TextView, TextViewStyle};
use gpui_kit::component::{ActiveTheme as _, Sizable as _};
use gpui_kit::*;
use paper_engine::Engine;

use crate::theme::metrics;

/// How long typing pauses before the note is saved.
const SAVE_DELAY: Duration = Duration::from_millis(600);

/// The note of one paper while its tab is open.
pub struct NoteEditor {
    engine: Arc<Engine>,
    item_id: String,
    input: Entity<TextareaState>,
    /// The text the library holds, as last read or saved.
    saved: String,
    /// The save that waits for typing to pause.
    pending: Option<Task<()>>,
    /// The library changed since the note was read, perhaps by another
    /// program such as the MCP server.
    stale: bool,
    _changes: Subscription,
}

impl NoteEditor {
    pub fn new(
        engine: Arc<Engine>,
        item_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let note = read(&engine, &item_id);
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder("Write a note in Markdown…")
                .default_value(note)
        });
        let changes = cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                this.schedule_save(cx);
            }
        });
        // The field may change line endings; compare with its own text.
        let saved = input.read(cx).value().to_string();
        Self {
            engine,
            item_id,
            input,
            saved,
            pending: None,
            stale: false,
            _changes: changes,
        }
    }

    pub fn item_id(&self) -> &str {
        &self.item_id
    }

    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.input.read(cx).focus_handle(cx)
    }

    fn schedule_save(&mut self, cx: &mut Context<Self>) {
        self.pending = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            let _ = this.update(cx, |this, cx| this.save(cx));
        }));
    }

    /// Saves the note now if it changed. An emptied note is removed.
    pub fn save(&mut self, cx: &mut Context<Self>) {
        self.pending = None;
        let text = self.input.read(cx).value().to_string();
        if text == self.saved {
            return;
        }
        match self.engine.save_note(&self.item_id, &text) {
            Ok(()) => self.saved = text,
            Err(error) => eprintln!("paper-app: cannot save the note: {error}"),
        }
    }

    /// Reads the note again before it shows next, unless it has unsaved
    /// edits.
    pub fn library_changed(&mut self) {
        self.stale = true;
    }

    /// Takes a change made outside this view. Unsaved edits win.
    fn refresh(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stale = false;
        if self.pending.is_some() || self.input.read(cx).value().as_ref() != self.saved {
            return;
        }
        let note = read(&self.engine, &self.item_id);
        if note != self.saved {
            self.input
                .update(cx, |input, cx| input.set_value(note, window, cx));
            self.saved = self.input.read(cx).value().to_string();
        }
    }

    /// The view's body under the sidebar's label: the editor, or with
    /// `preview` the note rendered. It fills the sidebar's height.
    pub fn view(
        &mut self,
        preview: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.stale {
            self.refresh(window, cx);
        }
        let theme = cx.theme();
        let (background, border, muted) = (theme.background, theme.border, theme.muted_foreground);
        let card = div()
            .id("note")
            .flex_1()
            .min_h_0()
            .mx(metrics::GAP)
            .mb(metrics::GAP)
            .flex()
            .flex_col()
            .rounded(metrics::NOTE_RADIUS)
            .border_1()
            .border_color(border)
            .bg(background)
            .text_size(metrics::NOTE_TEXT_SIZE)
            .line_height(metrics::NOTE_LINE_HEIGHT);
        if !preview {
            return card
                .child(
                    // The large field's padding is the note's padding.
                    Textarea::new(&self.input)
                        .large()
                        .appearance(false)
                        .aria_label("Note")
                        .text_size(metrics::NOTE_TEXT_SIZE)
                        .line_height(metrics::NOTE_LINE_HEIGHT)
                        .h(relative(1.)),
                )
                .into_any_element();
        }
        let text = self.input.read(cx).value();
        if text.trim().is_empty() {
            return card
                .px(metrics::NOTE_PADDING_X)
                .py(metrics::NOTE_PADDING_Y)
                .text_color(muted)
                .child("Nothing to preview yet.")
                .into_any_element();
        }
        let this = cx.entity().downgrade();
        card.child(
            TextView::markdown("note-preview", text)
                .style(TextViewStyle::default().heading_font_size(|level, _| {
                    px(metrics::NOTE_HEADING_SIZES[usize::from(level.clamp(1, 3)) - 1])
                }))
                .selectable(true)
                .scrollable(true)
                .px(metrics::NOTE_PADDING_X)
                .py(metrics::NOTE_PADDING_Y)
                .size_full()
                .on_task_toggle(move |event, window, cx| {
                    let _ = this.update(cx, |this, cx| this.toggle_task(event, window, cx));
                }),
        )
        .into_any_element()
    }

    /// Checks or unchecks a task from its box in the preview, as an edit of
    /// the Markdown that can be undone.
    fn toggle_task(
        &mut self,
        event: &TaskToggleEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut text = self.input.read(cx).value().to_string();
        if text.get(event.marker_range()).is_none() {
            return;
        }
        let marker = if event.checked() { "[x]" } else { "[ ]" };
        text.replace_range(event.marker_range(), marker);
        self.input
            .update(cx, |input, cx| input.replace_all(text, window, cx));
        self.schedule_save(cx);
        cx.notify();
    }
}

fn read(engine: &Engine, item_id: &str) -> String {
    engine
        .note(item_id)
        .unwrap_or_else(|error| {
            eprintln!("paper-app: cannot read the note: {error}");
            None
        })
        .unwrap_or_default()
}
