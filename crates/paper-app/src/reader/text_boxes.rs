//! Text boxes: the user's own text on a page. Like highlights, they live in
//! the library and never in the PDF.
//!
//! Add Text Box (the button in the controls or its key) puts one where the
//! user clicks next, ready to type in. A click on a box selects it, a drag
//! moves it on its page, and a click on the selected box, or Return, edits
//! its text. The handle at its right edge sets the width; the height follows
//! the text. The text is one size, in points, so it zooms with the page.
//!
//! Typing saves itself after a pause, and at once when the box closes. A box
//! left empty is gone.

use std::rc::Rc;
use std::time::Duration;

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::base::input::{InputEditorStyle, Textarea};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::input::{InputEvent, TextareaState, WrappingIndent, default_context_menu};
use gpui_kit::component::native_menu::NativeMenu;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use paper_engine::text_box::{FONT_NAME, LINE_HEIGHT, PADDING_X, PADDING_Y, TEXT_SIZE};
use paper_engine::{Annotation, AnnotationKind, AnnotationPatch, NewAnnotation, PageRect};
use paper_pdf::{PageSize, Rect};

use super::pins::Gesture;
use super::{Ink, Reader, ReaderEvent, State, is_covered, page_rect, pale, to_box};
use crate::markup;
use crate::theme::metrics;

/// A new box's width, and the narrowest one, in points. Near the page's
/// right edge a new box is as wide as the room there.
const NEW_WIDTH: f32 = 170.;
const MIN_WIDTH: f32 = 40.;
/// A press that moves less than this, in logical pixels, is a click.
const MIN_DRAG: f32 = 3.;
/// How long typing pauses before the text is saved.
const SAVE_DELAY: Duration = Duration::from_millis(600);
/// What the text field keeps free at the end of its lines, in logical
/// pixels. The field is wider by this, so its lines break where the page's do.
const FIELD_MARGIN: Pixels = px(10.);
/// The field grows with its text, up to more lines than a page holds.
const MAX_LINES: usize = 1000;
/// The id of a box the library does not have yet: it is saved with its
/// first text.
const NEW: &str = "";

/// The box being typed in. Its text is in the annotation as well.
pub(super) struct TextEdit {
    id: String,
    input: Entity<TextareaState>,
    /// The save that waits for typing to pause.
    save: Option<Task<()>>,
    /// The field's context menu took the keyboard, and gives it back.
    in_menu: bool,
    _changes: Subscription,
}

/// `area` moved the least that puts it on the page.
fn on_page(area: Rect, page: PageSize) -> Rect {
    let (width, height) = (area.right - area.left, area.top - area.bottom);
    let left = area.left.min(page.width - width).max(0.);
    let top = area.top.max(height).min(page.height);
    Rect {
        left,
        right: left + width,
        top,
        bottom: top - height,
    }
}

/// A new, empty box for a click at `(x, y)`: the first line starts there.
fn new_box((x, y): (f32, f32), page: PageSize) -> Rect {
    let left = x - PADDING_X;
    let width = NEW_WIDTH.min(page.width - left).max(MIN_WIDTH);
    let top = y + LINE_HEIGHT / 2. + PADDING_Y;
    let area = Rect {
        left,
        right: left + width,
        top,
        bottom: top - LINE_HEIGHT - 2. * PADDING_Y,
    };
    on_page(area, page)
}

fn stored(area: Rect) -> PageRect {
    PageRect {
        x0: area.left.into(),
        y0: area.bottom.into(),
        x1: area.right.into(),
        y1: area.top.into(),
    }
}

fn is_blank(annotation: &Annotation) -> bool {
    let text = annotation.comment.as_deref().unwrap_or_default();
    text.trim().is_empty()
}

impl Reader {
    /// Add Text Box: the next click on a page places one. Again, or Escape,
    /// ends that.
    pub fn toggle_adding_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page_count() == 0 {
            return;
        }
        let adding = !self.adding_text;
        self.stop_pinning(cx);
        self.adding_text = adding;
        self.close_card();
        self.close_text(cx);
        // For Escape.
        window.focus(&self.focus, cx);
        cx.emit(ReaderEvent::Used);
        cx.notify();
    }

    /// Puts an empty box at a window position on `page`, to type in.
    pub(super) fn add_text(
        &mut self,
        page: usize,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let State::Open { sizes, .. } = &self.state else {
            return;
        };
        let size = sizes[page];
        let Some(point) = self.page_point(page, at) else {
            return;
        };
        self.adding_text = false;
        self.selection = None;
        let now = std::time::SystemTime::now();
        self.annotations.push(Annotation {
            id: NEW.into(),
            attachment_id: self.attachment_id.clone(),
            kind: AnnotationKind::Text,
            page_index: page as i32,
            quads: Vec::new(),
            rect: stored(new_box(point, size)),
            color: markup::INKS[markup::last_ink(cx)].hex.into(),
            selected_text: None,
            comment: None,
            created_at: now,
            modified_at: now,
        });
        self.active = vec![NEW.into()];
        self.edit_text(window, cx);
    }

    /// The selected text box.
    pub(super) fn active_text(&mut self) -> Option<&mut Annotation> {
        let id = self.active.first()?;
        self.annotations
            .iter_mut()
            .find(|annotation| annotation.kind == AnnotationKind::Text && annotation.id == *id)
    }

    /// Opens the selected text box to type in, the caret after its text.
    /// False when none is selected.
    pub(super) fn edit_text(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(annotation) = self.active_text() else {
            return false;
        };
        let (id, text) = (
            annotation.id.clone(),
            annotation.comment.clone().unwrap_or_default(),
        );
        let reader = cx.entity().downgrade();
        let input = cx.new(|cx| {
            let mut input = TextareaState::new(window, cx)
                .auto_grow(1, MAX_LINES)
                .wrapping_indent(WrappingIndent::None)
                .placeholder("Text")
                .default_value(text);
            let end = input.value().len();
            input.set_selected_range(end..end, cx);
            let focus = input.focus_handle(cx);
            input.on_context_menu(Rc::new(move |_, capabilities, position, window, cx| {
                default_context_menu(NativeMenu::new(), capabilities).show(position, window, cx);
                // The system's menus leave the focus alone; the one drawn on
                // Linux takes it.
                let in_menu = !focus.is_focused(window);
                _ = reader.update(cx, |reader, _| {
                    if let Some(edit) = &mut reader.text_edit {
                        edit.in_menu = in_menu;
                    }
                });
            }));
            input
        });
        let changes = cx.subscribe_in(&input, window, |this, input, event, window, cx| {
            let Some(edit) = this.text_edit.as_mut().filter(|edit| edit.input == *input) else {
                return;
            };
            match event {
                InputEvent::Change => this.text_typed(cx),
                // ⌘Return, as in other apps' notes.
                InputEvent::PressEnter {
                    secondary: true, ..
                } => {
                    this.close_text(cx);
                    window.focus(&this.focus, cx);
                }
                // Switching to another app keeps the box open.
                InputEvent::Blur if window.is_window_active() => {
                    if !std::mem::take(&mut edit.in_menu) {
                        this.close_text(cx);
                    }
                }
                _ => {}
            }
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        self.text_edit = Some(TextEdit {
            id,
            input,
            save: None,
            in_menu: false,
            _changes: changes,
        });
        cx.notify();
        true
    }

    fn text_typed(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = &mut self.text_edit else {
            return;
        };
        let text = edit.input.read(cx).value().to_string();
        if let Some(annotation) = self.annotations.iter_mut().find(|a| a.id == edit.id) {
            annotation.comment = Some(text);
        }
        edit.save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_DELAY).await;
            _ = this.update(cx, |reader, cx| {
                if let Some(edit) = &mut reader.text_edit {
                    edit.save = None;
                    let id = edit.id.clone();
                    reader.save_text(&id, cx);
                }
            });
        }));
        cx.notify();
    }

    /// Ends typing: saves the text, or drops a box left empty. True when a
    /// box was open. The owner of the reader calls it before the reader goes.
    pub fn finish_text(&mut self) -> bool {
        let Some(edit) = self.text_edit.take() else {
            return false;
        };
        let empty = self
            .annotations
            .iter()
            .any(|annotation| annotation.id == edit.id && is_blank(annotation));
        if empty {
            if edit.id != NEW
                && let Err(error) = self.engine.delete_annotation(&edit.id)
            {
                eprintln!("paper-app: cannot remove the text box: {error}");
            }
            self.annotations
                .retain(|annotation| annotation.id != edit.id);
            self.active.clear();
        } else if edit.save.is_some() {
            self.store_text(&edit.id);
        }
        true
    }

    pub(super) fn close_text(&mut self, cx: &mut Context<Self>) {
        if self.finish_text() {
            cx.emit(ReaderEvent::AnnotationsChanged);
            cx.notify();
        }
    }

    /// Ends typing once the box's page has left the screen. The keyboard
    /// would go on to a field that is not there.
    pub(super) fn close_hidden_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.text_edit.as_ref().filter(|_| self.settled) else {
            return;
        };
        let shown = self.pages_on_screen();
        let hidden = self
            .annotations
            .iter()
            .find(|annotation| annotation.id == edit.id)
            .is_none_or(|annotation| !shown.contains(&(annotation.page_index as usize)));
        if hidden {
            self.close_text(cx);
            window.focus(&self.focus, cx);
        }
    }

    fn save_text(&mut self, id: &str, cx: &mut Context<Self>) {
        self.store_text(id);
        cx.emit(ReaderEvent::AnnotationsChanged);
        cx.notify();
    }

    /// Writes a box's text, color, and place to the library. An empty box
    /// waits for its first text.
    fn store_text(&mut self, id: &str) {
        let Some(at) = self.annotations.iter().position(|a| a.id == id) else {
            return;
        };
        let annotation = &mut self.annotations[at];
        if is_blank(annotation) {
            return;
        }
        if let Some(height) = self.text_heights.borrow().get(id) {
            annotation.rect.y0 = annotation.rect.y1 - f64::from(*height);
        }
        let saved = if id == NEW {
            self.engine.create_annotation(&NewAnnotation {
                attachment_id: annotation.attachment_id.clone(),
                kind: annotation.kind,
                page_index: annotation.page_index,
                quads: Vec::new(),
                rect: Some(annotation.rect),
                color: annotation.color.clone(),
                selected_text: None,
                comment: annotation.comment.clone(),
                text_before: None,
                text_after: None,
            })
        } else {
            let patch = AnnotationPatch {
                color: Some(annotation.color.clone()),
                comment: annotation.comment.clone(),
                rect: Some(annotation.rect),
            };
            self.engine.update_annotation(id, &patch)
        };
        match saved {
            Ok(saved) => {
                let edited = self.text_edit.iter_mut().map(|edit| &mut edit.id);
                for known in self.active.iter_mut().chain(edited) {
                    if known == id {
                        known.clone_from(&saved.id);
                    }
                }
                self.annotations[at] = saved;
            }
            Err(error) => eprintln!("paper-app: cannot save the text box: {error}"),
        }
    }

    /// A color dot in the bar over a text box.
    pub(super) fn color_text(&mut self, ink: usize, cx: &mut Context<Self>) {
        cx.set_global(markup::LastInk(ink));
        if let Some(annotation) = self.active_text() {
            annotation.color = markup::INKS[ink].hex.into();
            let id = annotation.id.clone();
            self.save_text(&id, cx);
        }
    }

    /// A press on a box selects it. The release tells a drag from a click.
    fn press_text(
        &mut self,
        id: &str,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        window.focus(&self.focus, cx);
        self.close_card();
        self.close_text(cx);
        self.selection = None;
        let again = self.active.first().is_some_and(|active| active == id);
        self.active = vec![id.into()];
        if let Some((page, area)) = self
            .active_text()
            .map(|text| (text.page_index as usize, page_rect(&text.rect)))
            && let Some((x, y)) = self.page_point(page, event.position)
        {
            self.gesture = Some(Gesture::MoveText {
                page,
                grab: (x - area.left, y - area.top),
                from: event.position,
                moved: false,
                again,
            });
        }
        cx.notify();
    }

    /// A press on the handle at the selected box's right edge.
    fn press_text_edge(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        cx.stop_propagation();
        // The box keeps the keyboard.
        if let Some((page, right)) = self
            .active_text()
            .map(|text| (text.page_index as usize, text.rect.x1 as f32))
            && let Some((x, _)) = self.page_point(page, event.position)
        {
            let grab = x - right;
            self.gesture = Some(Gesture::WidenText { page, grab });
            cx.notify();
        }
    }

    /// Goes on with a drag of the selected box or its edge.
    pub(super) fn drag_text(&mut self, gesture: Gesture, at: Point<Pixels>) {
        let State::Open { sizes, .. } = &self.state else {
            return;
        };
        let (Gesture::MoveText { page, .. } | Gesture::WidenText { page, .. }) = gesture else {
            return;
        };
        let size = sizes[page];
        let Some((x, y)) = self.page_point(page, at) else {
            return;
        };
        let measured = self
            .active
            .first()
            .and_then(|id| self.text_heights.borrow().get(id).copied());
        let Some(annotation) = self.active_text() else {
            return;
        };
        let mut area = page_rect(&annotation.rect);
        if let Some(height) = measured {
            area.bottom = area.top - height;
        }
        match gesture {
            Gesture::MoveText {
                grab, from, moved, ..
            } => {
                if !moved && ((at - from).magnitude() as f32) < MIN_DRAG {
                    return;
                }
                let (left, top) = (x - grab.0, y - grab.1);
                area = Rect {
                    left,
                    top,
                    right: left + area.right - area.left,
                    bottom: top + area.bottom - area.top,
                };
                annotation.rect = stored(on_page(area, size));
                if let Some(Gesture::MoveText { moved, .. }) = &mut self.gesture {
                    *moved = true;
                }
            }
            Gesture::WidenText { grab, .. } => {
                area.right = (x - grab).min(size.width).max(area.left + MIN_WIDTH);
                annotation.rect = stored(area);
            }
            _ => {}
        }
    }

    /// The button came up after a press on a box or its edge.
    pub(super) fn drop_text(
        &mut self,
        gesture: Gesture,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match gesture {
            Gesture::MoveText {
                moved: false,
                again,
                ..
            } => {
                if again {
                    self.edit_text(window, cx);
                }
            }
            _ => {
                if let Some(id) = self.active.first().cloned() {
                    self.save_text(&id, cx);
                }
            }
        }
    }

    /// The text boxes of a page as they look when no one works with them,
    /// each with its annotation's index and its color there.
    pub(super) fn page_texts(
        &self,
        page: usize,
        size: PageSize,
        page_box: (f32, f32),
        ink: Option<Ink>,
    ) -> Vec<(usize, Hsla, Div)> {
        let points = page_box.0 / size.width;
        self.annotations
            .iter()
            .enumerate()
            .filter(|(_, annotation)| {
                annotation.kind == AnnotationKind::Text && annotation.page_index as usize == page
            })
            .map(|(at, annotation)| {
                let area = to_box(page_rect(&annotation.rect), size, page_box);
                let color = markup::color(&annotation.color);
                let color = if is_covered(ink, area) {
                    pale(color)
                } else {
                    color
                };
                let text = div()
                    .absolute()
                    .left(area.left())
                    .top(area.top())
                    .w(area.size.width)
                    .px(px(PADDING_X * points))
                    .py(px(PADDING_Y * points))
                    .font_family(FONT_NAME)
                    .text_size(px(TEXT_SIZE * points))
                    .line_height(px(LINE_HEIGHT * points))
                    .text_color(color);
                (at, color, text)
            })
            .collect()
    }

    /// The text of a box where nothing edits it.
    pub(super) fn text_of(&self, at: usize) -> SharedString {
        let text = self.annotations[at].comment.clone();
        text.unwrap_or_default().into()
    }

    /// A page's text boxes to work with: they take the pointer, and the
    /// selected one has an outline and a handle.
    pub(super) fn live_texts(
        &self,
        page: usize,
        size: PageSize,
        page_box: (f32, f32),
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let points = page_box.0 / size.width;
        let ring = cx.theme().ring;
        let texts = self.page_texts(page, size, page_box, self.page_ink(page, page_box));
        texts
            .into_iter()
            .map(|(at, color, text)| {
                let annotation = &self.annotations[at];
                let id = annotation.id.clone();
                let selected = self.pane.active && self.active.first() == Some(&id);
                let edit = self.text_edit.as_ref().filter(|edit| edit.id == id);
                let heights = self.text_heights.clone();
                let measured = id.clone();
                let group = SharedString::from(format!("text-{id}"));
                let outline = div()
                    .absolute()
                    .inset(px(-1.))
                    .rounded(metrics::HAIR)
                    .border_1()
                    .map(|outline| {
                        if selected {
                            outline.border_color(ring)
                        } else {
                            outline
                                .border_color(transparent_black())
                                .group_hover(group.clone(), |outline| {
                                    outline.border_color(ring.opacity(0.4))
                                })
                        }
                    });
                let handle = div()
                    .id("text-edge")
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right(-metrics::TEXT_EDGE / 2.)
                    .w(metrics::TEXT_EDGE)
                    .flex()
                    .items_center()
                    .justify_center()
                    .block_mouse_except_scroll()
                    .cursor(CursorStyle::ResizeLeftRight)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, event, _, cx| this.press_text_edge(event, cx)),
                    )
                    .child(
                        div()
                            .w(metrics::TIGHT)
                            .h(metrics::INSET)
                            .rounded_full()
                            .bg(ring),
                    )
                    .test_support();
                let text = text
                    .id(ElementId::Name(format!("text-box-{id}").into()))
                    .group(group)
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                let height = f32::from(bounds.size.height) / points;
                                heights.borrow_mut().insert(measured, height);
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .child(outline)
                    // A drag that selects the page's text goes on under it.
                    .when(self.pressed.is_none(), |text| {
                        text.block_mouse_except_scroll()
                    });
                let text = match edit {
                    Some(edit) => {
                        // The page is white in Dark Mode too, so the caret
                        // has the text's color, not the theme's.
                        let style = InputEditorStyle {
                            foreground: color,
                            muted_foreground: color.opacity(0.45),
                            selection: cx.theme().selection,
                            caret: color,
                            ..InputEditorStyle::default()
                        };
                        edit.input
                            .update(cx, |input, _| input.set_editor_style(style));
                        let area = page_rect(&annotation.rect);
                        let width = (area.right - area.left - 2. * PADDING_X) * points;
                        text.cursor(CursorStyle::IBeam)
                            // The press is the field's; the page below would
                            // close the box.
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                div()
                                    .w(px(width) + FIELD_MARGIN)
                                    .child(Textarea::new(&edit.input)),
                            )
                    }
                    None => text
                        .role(Role::Button)
                        .aria_label(self.text_of(at))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event, window, cx| {
                                this.press_text(&id, event, window, cx)
                            }),
                        )
                        .child(self.text_of(at)),
                };
                text.when(selected, |text| text.child(handle))
                    .test_support()
                    .into_any_element()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use paper_pdf::PageSize;

    use super::{MIN_WIDTH, NEW_WIDTH, new_box, on_page};

    const LETTER: PageSize = PageSize {
        width: 612.,
        height: 792.,
    };

    /// A click near any edge still gives a box that is all on the page, and
    /// one in the right margin is as wide as the margin has room for.
    #[test]
    fn a_new_box_is_on_the_page() {
        let wide = new_box((100., 400.), LETTER);
        assert_eq!((wide.left, wide.right), (96., 96. + NEW_WIDTH));
        let margin = new_box((556., 400.), LETTER);
        assert_eq!((margin.left, margin.right), (552., 612.));
        let corner = new_box((610., 2.), LETTER);
        assert_eq!((corner.left, corner.right), (612. - MIN_WIDTH, 612.));
        assert_eq!(corner.bottom, 0.);
        assert_eq!(new_box((0., 791.), LETTER).top, 792.);
        assert_eq!(new_box((0., 791.), LETTER).left, 0.);
    }

    /// A box taller than the page shows its first lines.
    #[test]
    fn a_box_too_tall_for_the_page_starts_at_its_top() {
        let tall = paper_pdf::Rect {
            left: 10.,
            right: 110.,
            top: 500.,
            bottom: -400.,
        };
        let moved = on_page(tall, LETTER);
        assert_eq!((moved.top, moved.bottom), (792., -108.));
    }
}
