//! Highlights: the five colors, the floating bar over a selection or a
//! clicked highlight, and the conversion between selected lines and the
//! quads the library stores. The PDF file never changes; highlights live in
//! the library.

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::Sizable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use paper_engine::{PagePoint, Quad};
use paper_pdf::Rect;

use crate::reader::Reader;

pub struct Swatch {
    pub name: &'static str,
    pub hex: &'static str,
}

/// The highlight colors, light enough for black text on top. Libraries from
/// Paper 0.12.0 and older store the same five.
pub const SWATCHES: [Swatch; 5] = [
    Swatch {
        name: "Yellow",
        hex: "#FFE58A",
    },
    Swatch {
        name: "Green",
        hex: "#CFE8B8",
    },
    Swatch {
        name: "Blue",
        hex: "#BFD9F2",
    },
    Swatch {
        name: "Pink",
        hex: "#F7C6D0",
    },
    Swatch {
        name: "Purple",
        hex: "#DCCBEE",
    },
];

/// The color Highlight Selection (⇧⌘H) uses: the last one picked in any tab.
#[derive(Default)]
pub struct LastColor(pub usize);

impl Global for LastColor {}

pub fn last_color(cx: &App) -> usize {
    cx.try_global::<LastColor>().map_or(0, |last| last.0)
}

/// `#RRGGBB` as a color. A value the app did not write shows as yellow.
pub fn color(hex: &str) -> Hsla {
    let value = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0xFFE58A);
    rgb(value).into()
}

/// One selected line as a stored quad, with the corners in the order of a
/// PDF `QuadPoints` array, as Paper 0.12.0 and older wrote them too.
pub fn quad(line: Rect) -> Quad {
    let corner = |x: f32, y: f32| PagePoint {
        x: f64::from(x),
        y: f64::from(y),
    };
    Quad {
        top_left: corner(line.left, line.top),
        top_right: corner(line.right, line.top),
        bottom_left: corner(line.left, line.bottom),
        bottom_right: corner(line.right, line.bottom),
    }
}

/// The box around a stored quad.
pub fn quad_rect(quad: &Quad) -> Rect {
    let corners = [
        quad.top_left,
        quad.top_right,
        quad.bottom_left,
        quad.bottom_right,
    ];
    let (xs, ys) = (corners.map(|c| c.x as f32), corners.map(|c| c.y as f32));
    Rect {
        left: xs.into_iter().fold(f32::INFINITY, f32::min),
        right: xs.into_iter().fold(f32::NEG_INFINITY, f32::max),
        bottom: ys.into_iter().fold(f32::INFINITY, f32::min),
        top: ys.into_iter().fold(f32::NEG_INFINITY, f32::max),
    }
}

/// Random numbers for a stroke's shape, the same ones every time for the
/// same highlight, so a stroke does not change as the page scrolls or zooms.
struct Hand(u32);

impl Hand {
    fn new(id: &str, line: usize) -> Self {
        let seed = id.bytes().fold(0x811C_9DC5, |hash: u32, byte| {
            (hash ^ u32::from(byte)).wrapping_mul(0x0100_0193)
        });
        // Xorshift stays at zero once there.
        Self((seed ^ (line as u32 + 1).wrapping_mul(0x9E37_79B9)).max(1))
    }

    fn between(&mut self, from: f32, to: f32) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        from + (to - from) * (self.0 >> 8) as f32 / (1 << 24) as f32
    }

    /// The outline of one pass of the pen over `area`: slanted ends, and
    /// long edges that waver. `unit` is the size of a small slip.
    fn pass(&mut self, area: Bounds<Pixels>, unit: f32) -> Option<Path> {
        let (left, right) = (f32::from(area.left()), f32::from(area.right()));
        let (top, bottom) = (f32::from(area.top()), f32::from(area.bottom()));
        let slant = self.between(2., 4.) * unit;
        let tilt = self.between(-1.2, 1.2) * unit;
        let steps = ((right - left) / (26. * unit)).round().clamp(2., 60.) as usize;
        let mut edge = |y: f32, from: f32, to: f32| -> Vec<(f32, f32)> {
            (0..=steps)
                .map(|step| {
                    let along = step as f32 / steps as f32;
                    let waver = self.between(-0.8, 0.8) * unit;
                    (from + (to - from) * along, y + tilt * (along - 0.5) + waver)
                })
                .collect()
        };
        let over = edge(top, left + slant, right);
        let back = edge(bottom, right - slant, left);
        let at = |(x, y): (f32, f32)| point(px(x), px(y));
        // Through the middle of each step, so the edge has no corners.
        let along = |path: &mut PathBuilder, edge: &[(f32, f32)]| {
            for pair in edge[1..].windows(2) {
                let middle = ((pair[0].0 + pair[1].0) / 2., (pair[0].1 + pair[1].1) / 2.);
                path.curve_to(at(middle), at(pair[0]));
            }
            path.line_to(at(edge[edge.len() - 1]));
        };
        let middle = (top + bottom) / 2.;
        let mut path = PathBuilder::fill();
        path.move_to(at(over[0]));
        along(&mut path, &over);
        path.curve_to(at(back[0]), at((right + 1.5 * unit, middle)));
        along(&mut path, &back);
        path.curve_to(at(over[0]), at((left - 1.5 * unit, middle)));
        path.close();
        path.build().ok()
    }

    /// Thin level lines between the points `ends` picks.
    fn hairs(
        &mut self,
        count: usize,
        width: f32,
        mut ends: impl FnMut(&mut Self, f32) -> [(f32, f32); 2],
    ) -> Option<Path> {
        let mut path = PathBuilder::stroke(px(width));
        for hair in 0..count {
            let along = (hair as f32 + self.between(0.1, 0.9)) / count as f32;
            let [from, to] = ends(self, along);
            path.move_to(point(px(from.0), px(from.1)));
            path.line_to(point(px(to.0), px(to.1)));
        }
        path.build().ok()
    }
}

/// One line of a highlight, as a felt tip draws it: ink that wavers along
/// the line and slants at its ends, pools where the pen was put down and
/// lifted, and runs dry at the right. `line` is in the page's logical
/// pixels. Over the ink the stroke lets the text through.
pub fn stroke(
    line: Bounds<Pixels>,
    id: &str,
    index: usize,
    color: Hsla,
    over_ink: bool,
) -> impl IntoElement + use<> {
    let mut hand = Hand::new(id, index);
    let ink = canvas(
        |_, _, _| {},
        move |page, _, window, _| {
            let line = Bounds::new(page.origin + line.origin, line.size);
            // A line of 22 px has slips of about a pixel.
            let unit = f32::from(line.size.height) / 22.;
            let spread = px(4. * unit);
            if !window
                .content_mask()
                .bounds
                .intersects(&line.dilate(spread))
            {
                return;
            }
            paint_stroke(line, unit, color, over_ink, &mut hand, window)
        },
    )
    .size_full();
    div()
        .absolute()
        .size_full()
        .when(over_ink, |stroke| stroke.opacity(metrics::OVER_INK))
        .child(ink)
}

fn paint_stroke(
    line: Bounds<Pixels>,
    unit: f32,
    color: Hsla,
    over_ink: bool,
    hand: &mut Hand,
    window: &mut Window,
) {
    let (left, right) = (f32::from(line.left()), f32::from(line.right()));
    let (top, height) = (f32::from(line.top()), f32::from(line.size.height));
    let width = right - left;
    let pool = Hsla {
        l: color.l - 0.14,
        ..color
    };
    let area = |left: f32, top: f32, right: f32, bottom: f32| {
        Bounds::from_corners(point(px(left), px(top)), point(px(right), px(bottom)))
    };
    let mut paint = |path: Option<Path>, ink: Background| {
        if let Some(path) = path {
            window.paint_path(path, ink);
        }
    };
    let first = hand.pass(
        area(
            left - 2. * unit,
            top - unit,
            right + 2. * unit,
            top + height + 1.5 * unit,
        ),
        unit,
    );
    paint(first.clone(), color.opacity(0.85).into());
    // The pen went back over the lower part of the line.
    let second = area(
        left + hand.between(0., 4.) * unit,
        top + height * hand.between(0.4, 0.55),
        right - hand.between(2., 1. + (width / unit * 0.2).clamp(1., 25.)) * unit,
        top + height * hand.between(0.92, 1.),
    );
    paint(hand.pass(second, unit), color.opacity(0.4).into());
    // The fibers of the tip.
    let fibers = hand.hairs(5, 1.2 * unit, |hand, along| {
        let y = top + height * along;
        [
            (left + hand.between(0., 6.) * unit, y),
            (
                right - hand.between(0., 6.) * unit,
                y + hand.between(-0.6, 0.6) * unit,
            ),
        ]
    });
    paint(fibers, pool.opacity(0.14).into());
    for (angle, strength, reach) in [(90., 0.55, 9.), (270., 0.45, 7.)] {
        let reach = (reach * unit / width).min(0.3);
        let ink = linear_gradient(
            angle,
            linear_color_stop(pool.opacity(strength), 0.),
            linear_color_stop(pool.opacity(0.), reach),
        );
        paint(first.clone(), ink);
    }
    if !over_ink {
        // The paper shows where the ink ran out.
        let dry = hand.hairs(4, 0.8 * unit, |hand, along| {
            let y = top + height * along;
            let start = right - hand.between(5., (width / unit * 0.3).clamp(6., 38.)) * unit;
            [(start, y), (right, y + hand.between(-0.4, 0.4) * unit)]
        });
        paint(dry, white().opacity(0.5).into());
    }
    // A few fibers slide on past the end.
    let bristles = hand.hairs(4, 1.4 * unit, |hand, along| {
        let y = top + height * along;
        let past = right + hand.between(0.5, 2.4).powi(2) * unit;
        [(right - 4. * unit, y), (past, y)]
    });
    paint(bristles, color.opacity(0.6).into());
}

/// What the bar edits.
#[derive(Clone, PartialEq)]
pub enum BarTarget {
    /// The dots highlight the selection; Copy copies it.
    Selection,
    /// The dots recolor the highlight; the trash removes it.
    Highlight { color: String },
}

/// Five color dots, a divider, and Copy or Remove, in a small card.
pub fn bar(target: &BarTarget, cx: &mut Context<Reader>) -> impl IntoElement {
    let theme = cx.theme();
    let (accent, separator, hover_ring) =
        (theme.ring, theme.border, theme.foreground.opacity(0.25));
    let current = match target {
        BarTarget::Highlight { color } => SWATCHES
            .iter()
            .position(|swatch| swatch.hex.eq_ignore_ascii_case(color)),
        BarTarget::Selection => None,
    };
    let highlighting = *target == BarTarget::Selection;
    let dots = SWATCHES.iter().enumerate().map(|(index, swatch)| {
        let group = SharedString::from(format!("swatch-{index}"));
        let (label, tip) = if highlighting {
            (
                format!("Highlight {}", swatch.name),
                format!("Highlight in {}", swatch.name.to_lowercase()),
            )
        } else {
            (
                swatch.name.to_string(),
                format!("Make {}", swatch.name.to_lowercase()),
            )
        };
        div()
            .id(("swatch", index))
            .group(group.clone())
            .role(Role::Button)
            .aria_label(label)
            .size(metrics::DOT_TARGET)
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .tooltip(move |window, cx| {
                gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
            })
            .on_click(cx.listener(move |reader, _, _, cx| reader.pick(index, cx)))
            .child(
                div()
                    .size(metrics::DOT + metrics::RING * 2.)
                    .rounded_full()
                    .border(metrics::RING)
                    .when_else(
                        current == Some(index),
                        |ring| ring.border_color(accent),
                        |ring| {
                            ring.border_color(transparent_black())
                                .group_hover(group, |ring| ring.border_color(hover_ring))
                        },
                    )
                    .child(
                        div()
                            .size(metrics::DOT)
                            .rounded_full()
                            .bg(color(swatch.hex))
                            .border_1()
                            .border_color(separator),
                    ),
            )
            .test_support()
    });
    let action = match target {
        BarTarget::Selection => Button::new("markup-copy")
            .label("Copy")
            .tooltip("Copy the selected text")
            .ghost()
            .small()
            .on_click(cx.listener(|reader, _, _, cx| reader.copy(cx))),
        BarTarget::Highlight { .. } => Button::new("markup-remove")
            .icon(crate::icons::trash())
            .tooltip("Remove the highlight")
            .ghost()
            .small()
            .text_color(cx.theme().danger)
            .on_click(cx.listener(|reader, _, _, cx| reader.remove_highlight(cx))),
    };
    div()
        .id("markup-bar")
        .occlude()
        .h(metrics::BAR_HEIGHT)
        .px(metrics::BAR_PADDING)
        .flex()
        .flex_none()
        .items_center()
        .rounded(metrics::BAR_RADIUS)
        .bg(cx.theme().popover)
        .border_1()
        .border_color(separator)
        .shadow_md()
        .children(dots)
        .child(
            div()
                .mx(crate::theme::metrics::TIGHT)
                .w(px(1.))
                .h(metrics::DOT)
                .bg(separator),
        )
        .child(action)
}

pub mod metrics {
    use crate::theme::metrics::{CARD_RADIUS, CONTROLS_HEIGHT, GAP, HAIR};
    use gpui_kit::{Pixels, px};

    pub const BAR_HEIGHT: Pixels = CONTROLS_HEIGHT;
    pub const BAR_PADDING: Pixels = GAP;
    pub const BAR_RADIUS: Pixels = CARD_RADIUS;
    /// Between the bar and the text it is about.
    pub const BAR_OFFSET: Pixels = GAP;
    pub const DOT: Pixels = px(16.);
    pub const DOT_TARGET: Pixels = px(22.);
    pub const RING: Pixels = HAIR;
    /// A highlight over a dark fill: enough to see, and the text shows.
    pub const OVER_INK: f32 = 0.45;
}
