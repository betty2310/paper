//! Pinned boxes: the user drags a box around a figure, a table, or an
//! equation, and that piece of the page stays over the pages while they
//! scroll.
//!
//! A box starts with Pin a Box (the button in the controls or ⇧⌘B) and a
//! drag, or with ⌘ and a drag at any time. A panel shows the page itself,
//! not a copy: its bitmap is drawn for the panel's own size and zoom, one
//! pixel per device pixel, and highlights and search matches show in it.
//!
//! A panel is the box and nothing else, as if cut out of the page. Its
//! buttons show over its corner while the pointer is on it. A drag moves
//! it, its corners resize it in the box's shape, and ⌘-scroll or a pinch
//! zooms into it. Then a scroll moves the picture; until then a scroll over
//! the panel scrolls the pages. The panels stay inside the reader and under
//! its controls. A place is a share of the free room, so a panel at the right
//! edge stays there when the reader gets narrower.
//!
//! The boxes and their panels' places are saved with the machine's
//! settings, so they are back when the PDF opens again.

use std::time::{Duration, Instant};

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, IconName, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use paper_engine::{PageRect, PinnedBox};
use paper_pdf::{Area, PageSize, Rect};

use super::history::Place;
use super::{
    Ink, LANDING_ROOM, MAX_PIXELS, PageMarks, Reader, ReaderEvent, SETTLE, State, Target,
    ZOOM_PER_PIXEL, page_rect,
};
use crate::theme::metrics;

/// A drag shorter than this either way, in logical pixels, pins nothing.
const MIN_DRAG: f32 = 8.;
/// A new panel is as wide as its box is on the page, up to these shares of
/// the reader's room.
const NEW_WIDTH: f32 = 0.42;
const NEW_HEIGHT: f32 = 0.5;
/// How far each new panel is from the last when no spot is free.
const STEP: Pixels = px(28.);
/// How long a new panel takes from its box on the page to its place.
const FLY: Duration = Duration::from_millis(150);

/// One pinned box and its panel.
pub(super) struct Pin {
    id: usize,
    page: usize,
    /// In PDF user space.
    area: Rect,
    /// The panel's place in the free room, 0 to 1 each way.
    place: Point<f32>,
    /// The picture's width the user chose. A small reader shows it smaller.
    width: f32,
    /// 1 shows the whole box.
    zoom: f32,
    /// What is left of and above the picture's view, as a share of the
    /// whole picture.
    pan: Point<f32>,
    image: Option<PinImage>,
    rendering: bool,
    /// Where the box was on the page, and when it was pinned.
    from: Option<(Bounds<Pixels>, Instant)>,
}

struct PinImage {
    /// The page's size in device pixels when the box was cut from it.
    page: (u32, u32),
    area: Area,
    image: std::sync::Arc<RenderImage>,
}

/// A drag that belongs to the boxes, from the press to the release.
#[derive(Clone, Copy)]
pub(super) enum Gesture {
    /// Around a part of a page, in PDF user space.
    Draw {
        page: usize,
        from: (f32, f32),
        to: (f32, f32),
    },
    /// `grab` is where the pointer holds the panel, from its top left.
    Move { pin: usize, grab: Point<Pixels> },
    /// `fixed` is the corner across, in the room, and `grab` where the
    /// pointer is from the corner it drags.
    Resize {
        pin: usize,
        corner: Corner,
        fixed: Point<Pixels>,
        grab: Point<Pixels>,
    },
    /// The selected text box (see `text_boxes.rs`). `grab` is where the
    /// pointer holds it, from its top left, in points, and `from` the press
    /// in the window. A click on a box selected before, `again`, edits it.
    MoveText {
        page: usize,
        grab: (f32, f32),
        from: Point<Pixels>,
        moved: bool,
        again: bool,
    },
    /// The right edge of the selected text box, `grab` points from the
    /// pointer.
    WidenText { page: usize, grab: f32 },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Corner {
    const ALL: [(Corner, &str); 4] = [
        (Corner::TopLeft, "pin-top-left"),
        (Corner::TopRight, "pin-top-right"),
        (Corner::BottomLeft, "pin-bottom-left"),
        (Corner::BottomRight, "pin-bottom-right"),
    ];

    fn is_left(self) -> bool {
        matches!(self, Corner::TopLeft | Corner::BottomLeft)
    }

    fn is_top(self) -> bool {
        matches!(self, Corner::TopLeft | Corner::TopRight)
    }

    fn cursor(self) -> CursorStyle {
        if self.is_left() == self.is_top() {
            CursorStyle::ResizeUpLeftDownRight
        } else {
            CursorStyle::ResizeUpRightDownLeft
        }
    }

    /// This corner of `panel`.
    fn of(self, panel: Bounds<Pixels>) -> Point<Pixels> {
        point(
            if self.is_left() {
                panel.left()
            } else {
                panel.right()
            },
            if self.is_top() {
                panel.top()
            } else {
                panel.bottom()
            },
        )
    }

    fn across(self) -> Corner {
        match self {
            Corner::TopLeft => Corner::BottomRight,
            Corner::TopRight => Corner::BottomLeft,
            Corner::BottomLeft => Corner::TopRight,
            Corner::BottomRight => Corner::TopLeft,
        }
    }
}

/// The part of a reader `view` big that panels stay in: under the controls,
/// so neither covers the other, and inside the reader's edges.
fn room(view: Size<Pixels>) -> Bounds<Pixels> {
    let inset = metrics::CONTROLS_INSET;
    let top = metrics::CONTROLS_CLEARANCE + metrics::GAP;
    Bounds::new(
        point(inset, top),
        size(
            (view.width - inset * 2.).max(Pixels::ZERO),
            (view.height - top - inset).max(Pixels::ZERO),
        ),
    )
}

/// What a panel takes besides its picture: its border.
fn chrome() -> Size<Pixels> {
    let border = metrics::PIN_BORDER * 2.;
    size(border, border)
}

/// The size of a picture asked to be `width` wide, `shape` times as tall as
/// wide, in the most that fits in `room`, on whole device pixels.
fn picture_size(width: f32, shape: f32, room: Size<Pixels>, device: f32) -> Size<Pixels> {
    let most = room - chrome();
    let width = width
        .min(f32::from(most.width))
        .min(f32::from(most.height) / shape);
    let whole = |pixels: f32| px((pixels * device).round().max(1.) / device);
    size(whole(width), whole(width * shape))
}

/// The panel around a picture.
fn panel_size(picture: Size<Pixels>) -> Size<Pixels> {
    picture + chrome()
}

/// A place in the free room for a panel whose top left is at `origin`.
fn place_of(origin: Point<Pixels>, panel: Size<Pixels>, room: Size<Pixels>) -> Point<f32> {
    let share = |at: Pixels, free: Pixels| {
        if free > Pixels::ZERO {
            (at / free).clamp(0., 1.)
        } else {
            0.
        }
    };
    point(
        share(origin.x, room.width - panel.width),
        share(origin.y, room.height - panel.height),
    )
}

/// The panel at `place`, from the room's top left.
fn panel_at(place: Point<f32>, panel: Size<Pixels>, room: Size<Pixels>) -> Bounds<Pixels> {
    let free = |room: Pixels, panel: Pixels| (room - panel).max(Pixels::ZERO);
    Bounds::new(
        point(
            free(room.width, panel.width) * place.x,
            free(room.height, panel.height) * place.y,
        ),
        panel,
    )
}

/// The first free spot for a new panel: down the right edge, then down the
/// left one. With no spot free it goes over the others, a step away from
/// the top right for each.
fn free_spot(panel: Size<Pixels>, taken: &[Bounds<Pixels>], room: Size<Pixels>) -> Point<Pixels> {
    let gap = metrics::PAGE_GAP;
    let right = (room.width - panel.width).max(Pixels::ZERO);
    let mut tops = vec![Pixels::ZERO];
    tops.extend(taken.iter().map(|other| other.bottom() + gap));
    tops.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    for x in [right, Pixels::ZERO] {
        for y in &tops {
            let spot = Bounds::new(point(x, *y), panel);
            if spot.bottom() <= room.height && !taken.iter().any(|other| other.intersects(&spot)) {
                return spot.origin;
            }
        }
    }
    let step = STEP * (taken.len() % 5) as f32;
    point((right - step).max(Pixels::ZERO), step)
}

/// How far a picture this big can zoom in: as far as one bitmap still has a
/// pixel for each device pixel.
fn max_zoom(picture: Size<Pixels>, device: f32) -> f32 {
    let pixels = f32::from(picture.width) * f32::from(picture.height) * device * device;
    (MAX_PIXELS / pixels).sqrt().clamp(1., metrics::MAX_ZOOM)
}

/// The page's size in device pixels at which the box is `width` pixels
/// wide, and the box in it.
fn cut(area: Rect, page: PageSize, width: f32, height: f32) -> ((u32, u32), Area) {
    let across = width / (area.right - area.left);
    let down = height / (area.top - area.bottom);
    let whole = |pixels: f32| pixels.round().max(1.) as u32;
    let size = (whole(page.width * across), whole(page.height * down));
    let (width, height) = (whole(width).min(size.0), whole(height).min(size.1));
    let from = |at: f32, end: u32| (at.round().max(0.) as u32).min(end);
    let area = Area {
        x: from(area.left * across, size.0 - width),
        y: from((page.height - area.top) * down, size.1 - height),
        width,
        height,
    };
    (size, area)
}

impl Pin {
    pub(super) fn saved(saved: PinnedBox, id: usize) -> Option<Self> {
        let area = page_rect(&saved.rect);
        if area.right <= area.left || area.top <= area.bottom || saved.width <= 0. {
            return None;
        }
        Some(Self {
            id,
            page: usize::try_from(saved.page_index).ok()?,
            area,
            place: point(saved.x.clamp(0., 1.) as f32, saved.y.clamp(0., 1.) as f32),
            width: saved.width as f32,
            zoom: 1.,
            pan: Point::default(),
            image: None,
            rendering: false,
            from: None,
        })
    }

    /// This pin over a new revision of its PDF, drawn again from it.
    pub(super) fn revised(&self) -> Self {
        Self {
            image: None,
            rendering: false,
            from: None,
            ..*self
        }
    }

    fn to_save(&self) -> PinnedBox {
        PinnedBox {
            page_index: self.page as i32,
            rect: PageRect {
                x0: self.area.left.into(),
                y0: self.area.bottom.into(),
                x1: self.area.right.into(),
                y1: self.area.top.into(),
            },
            x: self.place.x.into(),
            y: self.place.y.into(),
            width: self.width.into(),
        }
    }

    /// The box's height over its width.
    fn shape(&self) -> f32 {
        (self.area.top - self.area.bottom) / (self.area.right - self.area.left)
    }

    fn picture(&self, room: Size<Pixels>, device: f32) -> Size<Pixels> {
        picture_size(self.width, self.shape(), room, device)
    }

    fn panel(&self, room: Size<Pixels>, device: f32) -> Bounds<Pixels> {
        panel_at(self.place, panel_size(self.picture(room, device)), room)
    }

    fn pan_to(&mut self, pan: Point<f32>) {
        let most = 1. - 1. / self.zoom;
        self.pan = point(pan.x.clamp(0., most), pan.y.clamp(0., most));
    }

    /// Zooms and keeps the spot of the picture at `at`, a share of its
    /// view, in place.
    fn zoom_to(&mut self, zoom: f32, at: Point<f32>) {
        let shift = 1. / self.zoom - 1. / zoom;
        self.zoom = zoom;
        self.pan_to(self.pan + point(at.x * shift, at.y * shift));
    }

    pub(super) fn take_image(&mut self) -> Option<std::sync::Arc<RenderImage>> {
        self.image.take().map(|image| image.image)
    }
}

impl Reader {
    /// Where the panels go, from the reader's top left, as of the last
    /// frame.
    fn pin_room(&self) -> Bounds<Pixels> {
        room(self.view.bounds.size)
    }

    fn pin_mut(&mut self, id: usize) -> Option<&mut Pin> {
        self.pins.iter_mut().find(|pin| pin.id == id)
    }

    /// The boxes saved for this PDF.
    pub(super) fn load_pins(&mut self, saved: Vec<PinnedBox>) {
        self.pins = saved
            .into_iter()
            .zip(1..)
            .filter_map(|(saved, id)| Pin::saved(saved, id))
            .collect();
        self.next_pin = self.pins.last().map_or(0, |pin| pin.id);
        self.saved_pins = self.pins.iter().map(|pin| (pin.page, pin.area)).collect();
    }

    /// Saves this reader's boxes, and keeps those that another reader of
    /// the same PDF saved.
    fn save_pins(&mut self) {
        let mut boxes = self.engine.pinned_boxes(&self.attachment_id);
        boxes.retain(|other| {
            !self.saved_pins.iter().any(|(page, area)| {
                other.page_index as usize == *page && page_rect(&other.rect) == *area
            })
        });
        boxes.extend(self.pins.iter().map(Pin::to_save));
        self.saved_pins = self.pins.iter().map(|pin| (pin.page, pin.area)).collect();
        if let Err(error) = self.engine.set_pinned_boxes(&self.attachment_id, boxes) {
            eprintln!("paper-app: cannot save the pinned boxes: {error}");
        }
    }

    /// Pin a Box (⇧⌘B): the next drag on a page draws one. Again, or
    /// Escape, ends that.
    pub fn toggle_pinning(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page_count() == 0 {
            return;
        }
        self.pinning = !self.pinning;
        self.adding_text = false;
        self.close_card();
        self.close_text(cx);
        // For Escape.
        window.focus(&self.focus, cx);
        cx.emit(ReaderEvent::Used);
        cx.notify();
    }

    /// Ends drawing a box, Pin a Box, and Add Text Box. False when none was
    /// on.
    pub(super) fn stop_pinning(&mut self, cx: &mut Context<Self>) -> bool {
        let drawing = matches!(self.gesture, Some(Gesture::Draw { .. }));
        if !self.pinning && !drawing && !self.adding_text {
            return false;
        }
        self.pinning = false;
        self.adding_text = false;
        if drawing {
            self.gesture = None;
        }
        cx.notify();
        true
    }

    /// Starts a box at a window position on `page`.
    pub(super) fn draw_box(&mut self, page: usize, at: Point<Pixels>, cx: &mut Context<Self>) {
        if let Some(from) = self.point_in_page(page, at) {
            let to = from;
            self.gesture = Some(Gesture::Draw { page, from, to });
            cx.notify();
        }
    }

    /// A window position as a point of the page, the nearest one when it is
    /// beside the page.
    fn point_in_page(&self, page: usize, at: Point<Pixels>) -> Option<(f32, f32)> {
        let State::Open { sizes, .. } = &self.state else {
            return None;
        };
        let size = sizes.get(page)?;
        let (x, y) = self.page_point(page, at)?;
        Some((x.clamp(0., size.width), y.clamp(0., size.height)))
    }

    /// Goes on with the drag. True when there is one.
    fn drag_to(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(gesture) = self.gesture else {
            return false;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            // The button came up where the reader did not see it.
            self.gesture = None;
            match gesture {
                Gesture::Draw { .. } => {}
                Gesture::MoveText { .. } | Gesture::WidenText { .. } => {
                    self.drop_text(gesture, window, cx)
                }
                Gesture::Move { .. } | Gesture::Resize { .. } => self.save_pins(),
            }
            cx.notify();
            return false;
        }
        let room = self.pin_room();
        let device = self.device;
        // In the room, where the panels are.
        let at = event.position - self.view.bounds.origin - room.origin;
        match gesture {
            Gesture::Draw { page, from, .. } => {
                if let Some(to) = self.point_in_page(page, event.position) {
                    self.gesture = Some(Gesture::Draw { page, from, to });
                }
            }
            Gesture::Move { pin, grab } => {
                if let Some(pin) = self.pin_mut(pin) {
                    let panel = pin.panel(room.size, device).size;
                    pin.place = place_of(at - grab, panel, room.size);
                }
            }
            Gesture::Resize {
                pin,
                corner,
                fixed,
                grab,
            } => {
                if let Some(pin) = self.pin_mut(pin) {
                    let shape = pin.shape();
                    let to = at - grab;
                    // The room on the dragged corner's side of the other.
                    let most = size(
                        if corner.is_left() {
                            fixed.x
                        } else {
                            room.size.width - fixed.x
                        },
                        if corner.is_top() {
                            fixed.y
                        } else {
                            room.size.height - fixed.y
                        },
                    );
                    let across = if corner.is_left() {
                        fixed.x - to.x
                    } else {
                        to.x - fixed.x
                    };
                    let down = if corner.is_top() {
                        fixed.y - to.y
                    } else {
                        to.y - fixed.y
                    };
                    let width = f32::from(across - chrome().width)
                        .max(f32::from(down - chrome().height) / shape)
                        .max(metrics::PIN_MIN_WIDTH.into());
                    let picture = picture_size(width, shape, most, device);
                    pin.width = picture.width.into();
                    let panel = panel_size(picture);
                    let origin = point(
                        if corner.is_left() {
                            fixed.x - panel.width
                        } else {
                            fixed.x
                        },
                        if corner.is_top() {
                            fixed.y - panel.height
                        } else {
                            fixed.y
                        },
                    );
                    pin.place = place_of(origin, panel, room.size);
                }
                self.settle_pins(cx);
            }
            Gesture::MoveText { .. } | Gesture::WidenText { .. } => {
                self.drag_text(gesture, event.position)
            }
        }
        cx.notify();
        true
    }

    /// The button came up. True when that ended a drag, and not a click
    /// that the page still gets.
    fn drop_gesture(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(gesture) = self.gesture.take() else {
            return false;
        };
        cx.notify();
        let (page, from, to) = match gesture {
            Gesture::Draw { page, from, to } => (page, from, to),
            Gesture::Move { .. } | Gesture::Resize { .. } => {
                self.save_pins();
                return true;
            }
            Gesture::MoveText { .. } | Gesture::WidenText { .. } => {
                self.drop_text(gesture, window, cx);
                return true;
            }
        };
        let least = MIN_DRAG / self.scale();
        if (to.0 - from.0).abs() < least || (to.1 - from.1).abs() < least {
            // ⌘-click on a link still follows it.
            return self.pinning;
        }
        self.pinning = false;
        self.pressed = None;
        self.pressed_link = None;
        self.selection = None;
        self.pin(
            page,
            Rect {
                left: from.0.min(to.0),
                bottom: from.1.min(to.1),
                right: from.0.max(to.0),
                top: from.1.max(to.1),
            },
        );
        true
    }

    /// Pins a part of `page` in a panel of its own.
    fn pin(&mut self, page: usize, area: Rect) {
        let State::Open { sizes, .. } = &self.state else {
            return;
        };
        let room = self.pin_room();
        let shape = (area.top - area.bottom) / (area.right - area.left);
        let width = ((area.right - area.left) * self.scale())
            .min(f32::from(room.size.width) * NEW_WIDTH)
            .min(f32::from(room.size.height) * NEW_HEIGHT / shape)
            .max(metrics::PIN_MIN_WIDTH.into());
        let panel = panel_size(picture_size(width, shape, room.size, self.device));
        let taken: Vec<Bounds<Pixels>> = self
            .pins
            .iter()
            .filter(|pin| pin.page < sizes.len())
            .map(|pin| pin.panel(room.size, self.device))
            .collect();
        let origin = free_spot(panel, &taken, room.size);
        let from = self.page_bounds.borrow().get(&page).map(|bounds| {
            let page_box = (bounds.size.width.into(), bounds.size.height.into());
            let mut from = super::to_box(area, sizes[page], page_box);
            from.origin += bounds.origin - self.view.bounds.origin - room.origin;
            (from, Instant::now())
        });
        self.next_pin += 1;
        self.pins.push(Pin {
            id: self.next_pin,
            page,
            area,
            place: place_of(origin, panel, room.size),
            width,
            zoom: 1.,
            pan: Point::default(),
            image: None,
            rendering: false,
            from,
        });
        self.save_pins();
    }

    fn unpin(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.pins.iter().position(|pin| pin.id == id) else {
            return;
        };
        if let Some(image) = self.pins.remove(at).take_image() {
            cx.drop_image(image, Some(window));
        }
        self.save_pins();
        cx.notify();
    }

    /// Jumps to where the box is on its page. Back returns.
    fn go_to_pin(&mut self, id: usize, cx: &mut Context<Self>) {
        let State::Open { sizes, .. } = &self.state else {
            return;
        };
        let Some((page, top)) = self
            .pins
            .iter()
            .find(|pin| pin.id == id)
            .and_then(|pin| Some((pin.page, sizes.get(pin.page)?.height - pin.area.top)))
        else {
            return;
        };
        let y = top - LANDING_ROOM;
        self.land_at(Place { page, y }, cx);
    }

    /// A press on a panel: it comes to the front, and the drag starts.
    fn grab_pin(
        &mut self,
        id: usize,
        event: &MouseDownEvent,
        gesture: impl FnOnce(Point<Pixels>, Bounds<Pixels>) -> Gesture,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        cx.emit(ReaderEvent::Used);
        let room = self.pin_room();
        let Some(at) = self.pins.iter().position(|pin| pin.id == id) else {
            return;
        };
        let pin = self.pins.remove(at);
        let pointer = event.position - self.view.bounds.origin - room.origin;
        self.gesture = Some(gesture(pointer, pin.panel(room.size, self.device)));
        self.pins.push(pin);
        cx.notify();
    }

    /// Moves a zoomed picture under its panel by `delta`.
    fn pan_pin(&mut self, id: usize, delta: Point<Pixels>, cx: &mut Context<Self>) {
        let (room, device) = (self.pin_room().size, self.device);
        if let Some(pin) = self.pin_mut(id) {
            let picture = pin.picture(room, device);
            let pan = point(
                pin.pan.x - delta.x / (picture.width * pin.zoom),
                pin.pan.y - delta.y / (picture.height * pin.zoom),
            );
            pin.pan_to(pan);
            cx.notify();
        }
    }

    /// Zooms a picture on `at`, a window position.
    fn zoom_pin(&mut self, id: usize, factor: f32, at: Point<Pixels>, cx: &mut Context<Self>) {
        let (room, device) = (self.pin_room(), self.device);
        let at = at - self.view.bounds.origin - room.origin;
        if let Some(pin) = self.pin_mut(id) {
            let picture = pin.picture(room.size, device);
            let panel = pin.panel(room.size, device);
            let left = panel.left() + metrics::PIN_BORDER;
            let top = panel.top() + metrics::PIN_BORDER;
            let at = point(
                ((at.x - left) / picture.width).clamp(0., 1.),
                ((at.y - top) / picture.height).clamp(0., 1.),
            );
            let zoom = (pin.zoom * factor).clamp(1., max_zoom(picture, device));
            pin.zoom_to(zoom, at);
            self.settle_pins(cx);
            cx.notify();
        }
    }

    /// A scroll over a panel. ⌘ zooms its picture, and a zoomed picture
    /// moves. Otherwise the pages under it scroll.
    fn scroll_pin(&mut self, id: usize, event: &ScrollEvent, cx: &mut Context<Self>) {
        let delta = event.delta.pixel_delta(px(20.));
        if event.modifiers.secondary(cx) {
            let factor = (f32::from(delta.y) * ZOOM_PER_PIXEL).exp();
            self.zoom_pin(id, factor, event.position, cx);
        } else if self.pin_mut(id).is_some_and(|pin| pin.zoom > 1.) {
            self.pan_pin(id, delta, cx);
        } else {
            return;
        }
        cx.stop_propagation();
    }

    /// The panels draw stretched until their size and zoom stop changing,
    /// so a zoom renders only its last size.
    fn settle_pins(&mut self, cx: &mut Context<Self>) {
        self._pins_settle = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLE).await;
            this.update(cx, |reader, cx| {
                reader._pins_settle = None;
                cx.notify();
            })
            .ok();
        }));
    }

    /// A panel's bitmap arrived. One that failed is not asked for again.
    pub(super) fn set_pin_image(
        &mut self,
        id: usize,
        page: (u32, u32),
        area: Area,
        image: std::sync::Arc<RenderImage>,
    ) -> Option<std::sync::Arc<RenderImage>> {
        let Some(pin) = self.pin_mut(id) else {
            // Closed since.
            return Some(image);
        };
        pin.rendering = false;
        pin.image
            .replace(PinImage { page, area, image })
            .map(|old| old.image)
    }

    /// The box being drawn, on its page.
    pub(super) fn drawn_box(
        &self,
        page: usize,
        size: PageSize,
        page_box: (f32, f32),
        cx: &App,
    ) -> Option<Div> {
        let Some(Gesture::Draw { page: on, from, to }) = self.gesture else {
            return None;
        };
        let area = Rect {
            left: from.0.min(to.0),
            bottom: from.1.min(to.1),
            right: from.0.max(to.0),
            top: from.1.max(to.1),
        };
        let bounds = super::to_box(area, size, page_box);
        let accent = cx.theme().ring;
        (on == page && !bounds.is_empty()).then(|| {
            div()
                .absolute()
                .left(bounds.left())
                .top(bounds.top())
                .w(bounds.size.width)
                .h(bounds.size.height)
                .border_1()
                .border_color(accent)
                .bg(accent.opacity(0.08))
        })
    }

    /// Over the pages while Pin a Box or Add Text Box is on: a crosshair, and
    /// the drag that draws the box or the click that places the text, also
    /// from a link or a citation.
    pub(super) fn pin_canvas(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        (self.pinning || self.adding_text).then(|| {
            div()
                .id("pin-canvas")
                .absolute()
                .inset_0()
                .block_mouse_except_scroll()
                .cursor(CursorStyle::Crosshair)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        if let Some((page, ..)) = this.point_under(event.position) {
                            if this.adding_text {
                                this.add_text(page, event.position, window, cx);
                            } else {
                                this.draw_box(page, event.position, cx);
                            }
                        }
                    }),
                )
        })
    }

    /// Follows a drag wherever the pointer goes, and before anything under
    /// it sees the event.
    pub(super) fn gesture_listener(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let reader = cx.entity().downgrade();
        let cursor = self.gesture.map(|gesture| match gesture {
            Gesture::Draw { .. } => CursorStyle::Crosshair,
            Gesture::Move { .. } => CursorStyle::Arrow,
            Gesture::Resize { corner, .. } => corner.cursor(),
            Gesture::MoveText { moved: false, .. } => CursorStyle::PointingHand,
            Gesture::MoveText { .. } => CursorStyle::ClosedHand,
            Gesture::WidenText { .. } => CursorStyle::ResizeLeftRight,
        });
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                if let Some(cursor) = cursor {
                    window.set_window_cursor_style(cursor);
                }
                let moved = reader.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture
                        && moved
                            .update(cx, |reader, cx| reader.drag_to(event, window, cx))
                            .unwrap_or(false)
                    {
                        cx.stop_propagation();
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture
                        && event.button == MouseButton::Left
                        && reader
                            .update(cx, |reader, cx| reader.drop_gesture(window, cx))
                            .unwrap_or(false)
                    {
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
    }

    /// The panels, the front one last.
    pub(super) fn pin_panels(&mut self, window: &Window, cx: &mut Context<Self>) -> Div {
        let room = self.pin_room();
        let layer = div()
            .absolute()
            .left(room.left())
            .right(metrics::CONTROLS_INSET)
            .top(room.top())
            .bottom(metrics::CONTROLS_INSET);
        // Before the first layout there is no room to size them for.
        if self.view.bounds.is_empty() {
            return layer;
        }
        let sizes = match &self.state {
            State::Open { sizes, .. } => sizes.clone(),
            _ => Vec::new(),
        };
        let mut panels = Vec::new();
        for at in 0..self.pins.len() {
            // A draft compiled to fewer pages keeps the box for later.
            if let Some(size) = sizes.get(self.pins[at].page) {
                panels.push(self.pin_panel(at, *size, room.size, window, cx));
            }
        }
        layer.children(panels)
    }

    fn pin_panel(
        &mut self,
        at: usize,
        page: PageSize,
        room: Size<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let device = window.scale_factor();
        let settled = self._pins_settle.is_none();
        let pin = &mut self.pins[at];
        let picture = pin.picture(room, device);
        // A panel that grew since may not zoom in as far.
        let zoom = pin.zoom.min(max_zoom(picture, device));
        if zoom != pin.zoom {
            pin.zoom_to(zoom, point(0.5, 0.5));
        }
        let panel = panel_size(picture);
        let rest = panel_at(pin.place, panel, room);
        let whole = size(picture.width * zoom, picture.height * zoom);
        let wanted = cut(
            pin.area,
            page,
            f32::from(whole.width) * device,
            f32::from(whole.height) * device,
        );
        let drawn = pin.image.as_ref().map(|image| (image.page, image.area));
        let request = drawn != Some(wanted) && (drawn.is_none() || settled) && !pin.rendering;
        pin.rendering |= request;
        let (id, index, area, place) = (pin.id, pin.page, pin.area, pin.place);
        // The bitmap, and its place as shares of the box.
        // Until the box's own arrives, the page's bitmap shows, so a new
        // panel is never blank.
        let image = match (&pin.image, self.pages.get(&index)) {
            (Some(own), _) => Some((own.image.clone(), Bounds::new(point(0., 0.), size(1., 1.)))),
            (None, Some(whole)) => {
                let (across, down) = (area.right - area.left, area.top - area.bottom);
                let place = Bounds::new(
                    point(-area.left / across, (area.top - page.height) / down),
                    size(page.width / across, page.height / down),
                );
                Some((whole.image.clone(), place))
            }
            _ => None,
        };
        let from = pin
            .from
            .filter(|(_, pinned)| pinned.elapsed() < FLY)
            .map(|(from, _)| from);
        // On whole device pixels, so the bitmap is not resampled.
        let snap = |x: Pixels| px((f32::from(x) * device).round() / device);
        let view = point(
            snap(whole.width * pin.pan.x),
            snap(whole.height * pin.pan.y),
        );
        if request {
            self.request(index, wanted.0, Target::Pin(id, wanted.1), cx);
        }

        // The page as big as the picture draws it, moved so that the box
        // is in view.
        let page_box = (
            f32::from(whole.width) * page.width / (area.right - area.left),
            f32::from(whole.height) * page.height / (area.top - area.bottom),
        );
        let corner = super::to_box(area, page, page_box).origin;
        let ink = image.as_ref().map(|(picture, place)| Ink {
            picture,
            place: Bounds::new(
                corner + point(whole.width * place.origin.x, whole.height * place.origin.y),
                size(
                    whole.width * place.size.width,
                    whole.height * place.size.height,
                ),
            ),
        });
        let PageMarks {
            under_ink,
            mut over_ink,
            ..
        } = self.page_marks(index, page, page_box, ink, cx);
        let texts = self.page_texts(index, page, page_box, ink).into_iter();
        over_ink.extend(texts.map(|(at, _, text)| text.child(self.text_of(at)).into_any_element()));
        let [under_ink, over_ink] = [under_ink, over_ink].map(|marks| {
            div()
                .absolute()
                .left(-corner.x - view.x)
                .top(-corner.y - view.y)
                .w(px(page_box.0))
                .h(px(page_box.1))
                .children(marks)
        });
        let zoomed = zoom > 1.;
        let theme = cx.theme();
        let (border, muted) = (theme.border, theme.muted_foreground);
        let inner = metrics::RADIUS - metrics::PIN_BORDER;
        let group = SharedString::from(format!("pin-{id}"));
        let tools = div()
            .id("pin-tools")
            .absolute()
            .top(metrics::PIN_TOOLS_INSET)
            .right(metrics::PIN_TOOLS_INSET)
            .flex()
            .p(px(1.))
            .rounded(theme.radius)
            .bg(crate::theme::raised(cx))
            .border_1()
            .border_color(border)
            .shadow_sm()
            .text_color(muted)
            .invisible()
            .group_hover(group.clone(), |tools| tools.visible())
            // They reach past a piece smaller than they are.
            .hover(|tools| tools.visible())
            // A press on a button is not the start of a drag.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| {
                    cx.stop_propagation();
                    cx.emit(ReaderEvent::Used);
                }),
            )
            .child(
                Button::new("pin-page")
                    .ghost()
                    .xsmall()
                    .label(format!("Page {}", index + 1))
                    .tooltip("Show on the page")
                    .on_click(cx.listener(move |this, _, _, cx| this.go_to_pin(id, cx))),
            )
            .when(zoomed, |tools| {
                tools.child(
                    Button::new("pin-zoom")
                        .ghost()
                        .xsmall()
                        .label(format!("{}%", (zoom * 100.).round()))
                        .tooltip("Show the whole box")
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(pin) = this.pin_mut(id) {
                                pin.zoom_to(1., Point::default());
                                cx.notify();
                            }
                        })),
                )
            })
            .child(
                Button::new("pin-close")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Close)
                    .tooltip("Unpin")
                    .on_click(cx.listener(move |this, _, window, cx| this.unpin(id, window, cx))),
            )
            .test_support();
        let ink = canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let Some((image, place)) = image else {
                    return;
                };
                // The whole box, of which `bounds` shows a part. A panel on
                // its way to its place shows all of it.
                let whole = size(bounds.size.width * zoom, bounds.size.height * zoom);
                let at = Bounds::new(
                    bounds.origin - view
                        + point(whole.width * place.origin.x, whole.height * place.origin.y),
                    size(
                        whole.width * place.size.width,
                        whole.height * place.size.height,
                    ),
                );
                let corners = Corners::all(inner);
                if let Err(error) = window.paint_image(bounds, at, corners, image, 0, false) {
                    eprintln!("paper-app: cannot paint a pinned box: {error}");
                }
            },
        )
        .absolute()
        .size_full();
        let picture = div()
            .id("pin-picture")
            .role(Role::Image)
            .aria_label(format!("Pinned from page {}", index + 1))
            .relative()
            .size_full()
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.grab_pin(
                        id,
                        event,
                        |at, panel| Gesture::Move {
                            pin: id,
                            grab: at - panel.origin,
                        },
                        cx,
                    )
                }),
            )
            .child(under_ink)
            .child(ink)
            .child(over_ink)
            .test_support();
        let corners = Corner::ALL.map(|(corner, name)| {
            let reach = -metrics::PIN_CORNER / 2.;
            div()
                .id(name)
                .absolute()
                .size(metrics::PIN_CORNER)
                .map(|area| match corner.is_left() {
                    true => area.left(reach),
                    false => area.right(reach),
                })
                .map(|area| match corner.is_top() {
                    true => area.top(reach),
                    false => area.bottom(reach),
                })
                .block_mouse_except_scroll()
                .cursor(corner.cursor())
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                        this.grab_pin(
                            id,
                            event,
                            |at, panel| Gesture::Resize {
                                pin: id,
                                corner,
                                fixed: corner.across().of(panel),
                                grab: at - corner.of(panel),
                            },
                            cx,
                        )
                    }),
                )
                .test_support()
        });
        div()
            .id(("pin", id))
            .group(group)
            .role(Role::Group)
            .aria_label(format!("Pinned box from page {}", index + 1))
            // Scrolling over a panel still scrolls the pages.
            .block_mouse_except_scroll()
            .on_scroll(cx.listener(move |this, event, _, cx| this.scroll_pin(id, event, cx)))
            .on_pinch(cx.listener(move |this, event: &PinchEvent, _, cx| {
                this.zoom_pin(id, 1. + event.delta, event.position, cx);
                cx.stop_propagation();
            }))
            .absolute()
            // The layout finds the free room of this frame, so a panel
            // keeps to its edge while the reader changes size.
            .left(relative(place.x))
            .ml(-panel.width * place.x)
            .top(relative(place.y))
            .mt(-panel.height * place.y)
            .w(panel.width)
            .h(panel.height)
            .rounded(metrics::RADIUS)
            .bg(white())
            .border(metrics::PIN_BORDER)
            .border_color(border)
            .shadow_lg()
            .child(picture)
            .child(tools)
            .children(corners)
            .test_support()
            .map(|panel| match from {
                None => panel.into_any_element(),
                Some(from) => panel
                    .with_animation(
                        ("pin-fly", id),
                        Animation::new(FLY).with_easing(ease_out_quint()),
                        move |panel, t| {
                            let lerp = |from: Pixels, to: Pixels| from + (to - from) * t;
                            panel
                                .ml_0()
                                .mt_0()
                                .left(lerp(from.left(), rest.left()))
                                .top(lerp(from.top(), rest.top()))
                                .w(lerp(from.size.width, rest.size.width))
                                .h(lerp(from.size.height, rest.size.height))
                        },
                    )
                    .into_any_element(),
            })
    }
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Bounds, Pixels, Point, Size, point, px, size};
    use paper_engine::{PageRect, PinnedBox};
    use paper_pdf::{Area, PageSize, Rect};

    use super::{Pin, chrome, cut, free_spot, panel_at, picture_size, place_of};

    const ROOM: Size<Pixels> = Size {
        width: px(800.),
        height: px(600.),
    };

    fn taken(place: Point<f32>, panel: Size<Pixels>) -> Bounds<Pixels> {
        panel_at(place, panel, ROOM)
    }

    /// A panel dragged to the right edge stays there when the reader gets
    /// narrower, and one dragged past an edge stops at it.
    #[test]
    fn a_panel_keeps_to_its_edge_in_a_reader_of_another_size() {
        let panel = size(px(300.), px(200.));
        let place = place_of(point(px(700.), px(100.)), panel, ROOM);
        assert_eq!(place, point(1., 0.25));
        let narrow = size(px(400.), px(600.));
        let there = panel_at(place, panel, narrow);
        assert_eq!(there.origin, point(px(100.), px(100.)));
        // No free room: at the start, and no division by zero to save.
        let place = place_of(point(px(5.), px(5.)), panel, size(px(300.), px(100.)));
        assert_eq!(place, point(0., 0.));
    }

    /// The picture keeps the box's shape and fits both ways.
    #[test]
    fn a_picture_fits_the_room_in_the_box_s_shape() {
        // Fits as asked.
        assert_eq!(picture_size(400., 0.5, ROOM, 2.), size(px(400.), px(200.)));
        // Three times as tall as wide: the height, less the panel's title
        // bar and border, decides.
        let most = ROOM.height - chrome().height;
        let tall = picture_size(400., 3., ROOM, 2.);
        assert!((tall.height - most).abs() <= px(0.5), "{tall:?}");
        assert!(tall.width < px(200.), "{tall:?}");
        // On whole device pixels at 1×.
        let odd = picture_size(301.4, 0.33, ROOM, 1.);
        assert_eq!(odd, size(px(301.), px(99.)));
    }

    /// New panels go down the right edge, then down the left one.
    #[test]
    fn new_panels_do_not_cover_the_others() {
        let panel = size(px(300.), px(250.));
        let first = free_spot(panel, &[], ROOM);
        assert_eq!(first, point(px(500.), px(0.)));
        let mut all = vec![Bounds::new(first, panel)];
        for expected in [(500., 262.), (0., 0.), (0., 262.)] {
            let spot = free_spot(panel, &all, ROOM);
            assert_eq!(spot, point(px(expected.0), px(expected.1)));
            all.push(Bounds::new(spot, panel));
        }
        // No spot is left, so it goes over the others but on none of them.
        let spot = free_spot(panel, &all, ROOM);
        assert!(all.iter().all(|other| other.origin != spot));
        // One in the middle of the right edge leaves no spot there.
        let middle = taken(point(1., 0.5), panel);
        assert_eq!(free_spot(panel, &[middle], ROOM).x, px(0.));
    }

    /// The bitmap is cut from a page drawn so that the box has exactly the
    /// picture's pixels, measured from the page's top.
    #[test]
    fn a_box_is_cut_at_the_picture_s_own_pixels() {
        let page = PageSize {
            width: 600.,
            height: 800.,
        };
        let area = Rect {
            left: 60.,
            bottom: 500.,
            right: 360.,
            top: 700.,
        };
        let (size, cut_out) = cut(area, page, 900., 600.);
        assert_eq!(size, (1800, 2400));
        assert_eq!(
            cut_out,
            Area {
                x: 180,
                y: 300,
                width: 900,
                height: 600
            }
        );
        // A box at the page's far corner stays inside it after rounding.
        let area = Rect {
            left: 499.7,
            bottom: 0.,
            right: 600.,
            top: 33.3,
        };
        let (size, cut_out) = cut(area, page, 401., 133.);
        assert!(cut_out.x + cut_out.width <= size.0);
        assert!(cut_out.y + cut_out.height <= size.1);
    }

    /// Zooming keeps what is under the pointer there, and zooming out again
    /// shows the whole box.
    #[test]
    fn a_zoom_keeps_the_spot_under_the_pointer() {
        let saved = PinnedBox {
            rect: PageRect {
                x0: 0.,
                y0: 0.,
                x1: 300.,
                y1: 200.,
            },
            width: 300.,
            ..PinnedBox::default()
        };
        let mut pin = Pin::saved(saved, 1).unwrap();
        let at = point(0.75, 0.25);
        let under = |pin: &Pin| (pin.pan.x + at.x / pin.zoom, pin.pan.y + at.y / pin.zoom);
        pin.zoom_to(2., at);
        pin.zoom_to(4., at);
        assert_eq!(under(&pin), (0.75, 0.25));
        pin.pan_to(point(2., -1.));
        assert_eq!(pin.pan, point(0.75, 0.));
        pin.zoom_to(1., at);
        assert_eq!(pin.pan, point(0., 0.));
    }
}
