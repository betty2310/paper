//! Present in the same window. The regular workspace stays intact, including
//! the reader's scroll position, so leaving is at most one jump for Back.

use super::Workspace;
use crate::theme::{TypeScale as _, metrics};
use crate::{Present, ToggleFullScreen, reader::Reader};
use gpui_kit::component::WindowExt as _;
use gpui_kit::*;
use std::time::Duration;

pub(super) struct Presentation {
    reader: Entity<Reader>,
    slides: Slides,
    was_fullscreen: bool,
    seen_fullscreen: bool,
    exiting: Option<Task<()>>,
    idle: Task<()>,
}

struct Slides {
    page: usize,
    count: usize,
    blank: Option<Hsla>,
    digits: String,
}

impl Workspace {
    pub(super) fn present(&mut self, _: &Present, window: &mut Window, cx: &mut Context<Self>) {
        let Some(reader) = self.front_reader().cloned() else {
            return;
        };
        if reader.read(cx).page_count() == 0
            || self.palette.is_some()
            || self.add_doi.is_some()
            || window.has_active_dialog(cx)
        {
            return;
        }
        let was_fullscreen = window.is_fullscreen();
        self.presentation = Some(Presentation {
            slides: Slides {
                page: reader.read(cx).current_page(),
                count: reader.read(cx).page_count(),
                blank: None,
                digits: String::new(),
            },
            reader,
            was_fullscreen,
            seen_fullscreen: was_fullscreen,
            exiting: None,
            idle: self.hide_pointer_later(window, cx),
        });
        window.focus(&self.focus, cx);
        if !was_fullscreen {
            window.toggle_fullscreen();
        }
        cx.notify();
    }

    fn hide_pointer_later(&self, window: &mut Window, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            _ = this.update_in(cx, |this, window, _| {
                if window.is_window_active() && window.is_window_hovered() {
                    this.platform.hide_cursor_until_mouse_moves();
                }
            });
        })
    }

    pub(super) fn presentation_bounds_changed(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(show) = self.presentation.as_mut() else {
            return;
        };
        // A resize can precede the confirmation from the window manager.
        if window.is_fullscreen() {
            show.seen_fullscreen = true;
        } else if show.seen_fullscreen {
            self.restore_reader(window, cx);
        }
    }

    fn end_presentation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(show) = &mut self.presentation else {
            return;
        };
        if show.was_fullscreen || !window.is_fullscreen() {
            self.restore_reader(window, cx);
        } else if show.exiting.is_none() {
            // Jump only after the window returns to reading size. Otherwise
            // fit width can move the last page during the macOS animation.
            show.seen_fullscreen = true;
            show.exiting = Some(cx.spawn_in(window, async move |this, cx| {
                // A window manager can decline the request or omit a resize.
                cx.background_executor().timer(Duration::from_secs(1)).await;
                _ = this.update_in(cx, Self::restore_reader);
            }));
            window.toggle_fullscreen();
        }
    }

    fn restore_reader(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(show) = self.presentation.take() else {
            return;
        };
        if let Some(reader) = self.front_reader()
            && reader.read(cx).attachment_id == show.reader.read(cx).attachment_id
            && reader.read(cx).page_count() > 0
        {
            reader.update(cx, |reader, cx| {
                let page = show.slides.page.min(reader.page_count() - 1);
                if page != reader.current_page() {
                    reader.go_to_page(page, cx);
                }
            });
        }
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn slide_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let mods = key.modifiers;
        if mods.control || mods.platform || mods.alt {
            return;
        }
        if key.key == "escape" {
            self.end_presentation(window, cx);
        } else if let Some(show) = &mut self.presentation {
            show.slides.input(&key.key, mods.shift);
            cx.notify();
        }
    }

    pub(super) fn render_presentation(
        &self,
        show: &Presentation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let slides = &show.slides;
        let mut root = div()
            .size_full()
            .occlude()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .bg(slides.blank.unwrap_or_else(black))
            .track_focus(&self.focus)
            .on_action(
                cx.listener(|this, _: &Present, window, cx| this.end_presentation(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ToggleFullScreen, window, cx| {
                if let Some(show) = &mut this.presentation {
                    show.was_fullscreen = false;
                }
                this.end_presentation(window, cx);
            }))
            .on_key_down(cx.listener(Self::slide_key))
            .on_mouse_move(cx.listener(|this, _, window, cx| {
                let idle = this.hide_pointer_later(window, cx);
                if let Some(show) = &mut this.presentation {
                    show.idle = idle;
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if let Some(show) = &mut this.presentation {
                        show.slides.next();
                        cx.notify();
                    }
                }),
            );
        if slides.blank.is_none() {
            root = root.child(
                show.reader
                    .update(cx, |reader, cx| reader.slide(slides.page, window, cx)),
            );
        }
        if !slides.digits.is_empty() {
            root = root.child(
                div()
                    .absolute()
                    .bottom(metrics::LIBRARY_PADDING)
                    .bg(black().opacity(0.85))
                    .rounded(metrics::CARD_RADIUS)
                    .px(metrics::PADDING)
                    .py(metrics::INSET)
                    .text_color(white())
                    .text_display()
                    .child(format!("Page {} of {}   ↵", slides.digits, slides.count)),
            );
        }
        root
    }
}

impl Slides {
    fn go(&mut self, page: usize) {
        self.blank = None;
        self.digits.clear();
        self.page = page;
    }

    fn next(&mut self) {
        self.go((self.page + 1).min(self.count - 1));
    }

    fn input(&mut self, key: &str, shift: bool) {
        match (key, shift) {
            ("left" | "up" | "pageup", false) | ("space", true) => {
                self.go(self.page.saturating_sub(1))
            }
            ("right" | "down" | "pagedown" | "space", false) => self.next(),
            ("home", false) => self.go(0),
            ("end", false) => self.go(self.count - 1),
            ("b" | "." | "w", false) => {
                self.digits.clear();
                self.blank = self
                    .blank
                    .is_none()
                    .then(|| if key == "w" { white() } else { black() });
            }
            ("backspace", false) => {
                self.digits.pop();
            }
            (digit, false) if digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit() => {
                self.blank = None;
                if self.digits.len() < self.count.to_string().len() {
                    self.digits.push_str(digit);
                }
            }
            ("enter", false) => {
                if let Ok(n) = self.digits.parse::<usize>()
                    && (1..=self.count).contains(&n)
                {
                    self.go(n - 1);
                } else {
                    self.digits.clear();
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Slides, black, white};

    #[test]
    fn keys_stop_at_both_ends_and_use_printed_page_numbers() {
        let mut slides = Slides {
            page: 0,
            count: 12,
            blank: None,
            digits: String::new(),
        };
        for (key, expected) in [
            ("up", 0),
            ("right", 1),
            ("down", 2),
            ("left", 1),
            ("up", 0),
            ("end", 11),
            ("pagedown", 11),
            ("pageup", 10),
            ("home", 0),
        ] {
            slides.input(key, false);
            assert_eq!(slides.page, expected, "{key}");
        }
        for key in ["1", "3", "enter"] {
            slides.input(key, false);
        }
        assert_eq!(slides.page, 0);
        for key in ["1", "2", "backspace", "0", "enter"] {
            slides.input(key, false);
        }
        assert_eq!(slides.page, 9);
        slides.input("space", true);
        assert_eq!(slides.page, 8);
        slides.input("b", false);
        assert_eq!(slides.blank, Some(black()));
        slides.input(".", false);
        assert_eq!(slides.blank, None);
        slides.input("w", false);
        assert_eq!(slides.blank, Some(white()));
        slides.next();
        assert_eq!(slides.blank, None);
        assert_eq!(slides.page, 9);
    }
}
