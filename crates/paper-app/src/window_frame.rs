//! The library window's frame across launches: what the settings keep of it,
//! and where the next window opens.

use gpui_kit::*;
use paper_engine::WindowState;

use crate::theme::metrics;

/// The window's frame as the settings keep it. A full screen window gives
/// the frame it returns to, or `None` where the system does not tell it.
pub fn current(window: &Window, cx: &App) -> Option<WindowState> {
    // Without the shadow that GPUI draws around a window on Linux, or the
    // window would grow with every launch.
    let bounds = window.inner_window_bounds();
    if window.is_fullscreen() && matches!(bounds, WindowBounds::Windowed(_)) {
        return None;
    }
    let maximized = matches!(bounds, WindowBounds::Maximized(_));
    let bounds = bounds.get_bounds();
    Some(WindowState {
        x: f32::from(bounds.origin.x).into(),
        y: f32::from(bounds.origin.y).into(),
        width: f32::from(bounds.size.width).into(),
        height: f32::from(bounds.size.height).into(),
        maximized,
        display: window
            .display(cx)
            .and_then(|display| Some(display.uuid().ok()?.to_string())),
    })
}

/// Where the window opens, and on which display: as it was left, or in the
/// middle of the main display when that display is gone or none was saved.
pub fn restored(saved: Option<WindowState>, cx: &App) -> (WindowBounds, Option<DisplayId>) {
    let Some(saved) = saved else {
        let size = size(metrics::WINDOW_WIDTH, metrics::WINDOW_HEIGHT);
        return (WindowBounds::centered(None, size, cx), None);
    };
    let frame = Bounds::new(
        point(px(saved.x as f32), px(saved.y as f32)),
        size(px(saved.width as f32), px(saved.height as f32)).max(&metrics::WINDOW_MIN_SIZE),
    );
    let display = saved.display.and_then(|saved| {
        cx.displays()
            .into_iter()
            .find(|display| display.uuid().is_ok_and(|id| id.to_string() == saved))
    });
    let bounds = match &display {
        Some(display) => fit(frame, display.visible_bounds()),
        None => Bounds::centered(None, frame.size, cx),
    };
    let bounds = match saved.maximized {
        true => WindowBounds::Maximized(bounds),
        false => WindowBounds::Windowed(bounds),
    };
    (bounds, display.map(|display| display.id()))
}

/// `frame` moved, and made smaller if it has to be, so that all of it is in
/// `room`. The display may have a lower resolution or a larger Dock now.
fn fit(frame: Bounds<Pixels>, room: Bounds<Pixels>) -> Bounds<Pixels> {
    let size = frame.size.min(&room.size);
    let last = room.bottom_right() - point(size.width, size.height);
    Bounds::new(frame.origin.min(&last).max(&room.origin), size)
}

#[cfg(test)]
mod tests {
    use gpui_kit::{Bounds, point, px, size};

    use super::fit;

    #[test]
    fn a_frame_stays_where_it_was_unless_it_would_be_off_the_display() {
        let frame = |x: f32, y: f32, width: f32, height: f32| {
            Bounds::new(point(px(x), px(y)), size(px(width), px(height)))
        };
        // A second display on Windows and X11, right of the first, with a
        // bar at its top.
        let room = frame(1920., 30., 1440., 870.);
        for (saved, opened) in [
            (
                frame(2000., 100., 1000., 700.),
                frame(2000., 100., 1000., 700.),
            ),
            // Off the right and the bottom edge, then the left and the top.
            (
                frame(3000., 500., 1000., 700.),
                frame(2360., 200., 1000., 700.),
            ),
            (
                frame(1500., 0., 1000., 700.),
                frame(1920., 30., 1000., 700.),
            ),
            // Wider than the display, so only its height stays.
            (
                frame(1900., 90., 2400., 700.),
                frame(1920., 90., 1440., 700.),
            ),
        ] {
            assert_eq!(fit(saved, room), opened, "{saved:?}");
        }
    }
}
