//! Highlights: the five colors, the floating bar over a selection or a
//! clicked highlight, and the conversion between selected lines and the
//! quads the library stores. The PDF file never changes; highlights live in
//! the library, as in the Swift app.

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Icon, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use paper_engine::{PagePoint, Quad};
use paper_pdf::Rect;

use crate::reader::Reader;

pub struct Swatch {
    pub name: &'static str,
    pub hex: &'static str,
}

/// The Swift app's highlight colors, light enough for black text on top.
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
/// PDF `QuadPoints` array, as the Swift app writes them.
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

/// Lucide's trash (ISC license). The app's icon bundle holds only the icons
/// `IconName` lists, and trash is not one of them.
const TRASH: &[u8] = br#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M10 11v6"/><path d="M14 11v6"/><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6"/><path d="M3 6h18"/><path d="M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/></svg>"#;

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
            .icon(Icon::default().data(TRASH))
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
        .child(div().mx(px(4.)).w(px(1.)).h(metrics::DOT).bg(separator))
        .child(action)
}

pub mod metrics {
    use gpui_kit::{Pixels, px};

    pub const BAR_HEIGHT: Pixels = px(36.);
    pub const BAR_PADDING: Pixels = px(8.);
    pub const BAR_RADIUS: Pixels = px(8.);
    /// Between the bar and the text it is about.
    pub const BAR_OFFSET: Pixels = px(8.);
    pub const DOT: Pixels = px(16.);
    pub const DOT_TARGET: Pixels = px(24.);
    pub const RING: Pixels = px(2.);
}
