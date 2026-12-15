//! Measures the running app: startup, frame work while it scrolls, the time
//! to the first page of a PDF, and memory. Adapted from Eldir's harness.
//!
//! `paper-app <library> --bench <seconds> [--out <json>]` runs the normal
//! window and drives it through these phases, each `seconds` long:
//!
//! 1. `library_scroll`: the library scrolls 30 px on each frame.
//! 2. `open`: the first paper with a PDF opens in a reader tab.
//! 3. `reader_scroll`: the reader scrolls 40 px on each frame, so new pages
//!    render and reach the GPU while it scrolls.
//! 4. `three_open`: two more papers open; memory is read with three tabs.
//!
//! While it scrolls, the window asks for a frame at each display refresh.
//! A display shows at most its refresh rate (60 Hz on many Macs), so the
//! report gives each frame's work too: GPUI's own time in `Window::draw`
//! (layout, prepaint, and paint). A frame fits 120 fps when its work is
//! under 8.33 ms.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::*;
use hdrhistogram::Histogram;
use serde_json::{Value, json};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};

use crate::workspace::Workspace;

/// Frames this soon after the first frame or a phase change are left out:
/// GPUI compiles shaders and fills the glyph atlas then.
const WARM_UP: Duration = Duration::from_millis(500);
/// One frame at 120 fps, in nanoseconds.
const BUDGET_120_NS: u64 = 1_000_000_000 / 120;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scroll {
    None,
    Library,
    Reader,
}

pub struct BenchOptions {
    pub seconds: f64,
    pub out: Option<PathBuf>,
}

#[derive(Default)]
struct Log {
    /// When each frame was on its way to the screen, and whether the window
    /// was active then (GPUI limits other windows to 30 fps).
    frames: Vec<(Instant, bool)>,
    display: Option<Value>,
}

pub struct Bench {
    log: Rc<RefCell<Log>>,
    scroll: Rc<Cell<Scroll>>,
    asked_for_front: Cell<bool>,
    _run: Task<()>,
}

impl Bench {
    pub fn start(
        options: BenchOptions,
        process_start: Instant,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let log = Rc::new(RefCell::new(Log::default()));
        let scroll = Rc::new(Cell::new(Scroll::None));
        let run = cx.spawn({
            let (log, scroll) = (log.clone(), scroll.clone());
            async move |workspace, cx| {
                let report = run(&options, process_start, &log, &scroll, &workspace, cx).await;
                let text = format!("{report:#}\n");
                match &options.out {
                    Some(path) => {
                        if let Err(error) = std::fs::write(path, &text) {
                            eprintln!("cannot write {}: {error}", path.display());
                        }
                    }
                    None => print!("{text}"),
                }
                cx.update(|cx| cx.quit());
            }
        });
        Self {
            log,
            scroll,
            asked_for_front: Cell::new(false),
            _run: run,
        }
    }

    /// What to scroll on this frame. The workspace asks on each render.
    pub fn scroll(&self) -> Scroll {
        self.scroll.get()
    }

    /// Called from the workspace's render, so that each frame is in the log.
    pub fn on_render(&self, window: &mut Window, cx: &App) {
        if !self.asked_for_front.replace(true) {
            cx.activate(true);
            window.activate_window();
        }
        let log = self.log.clone();
        window.on_next_frame(move |window, cx| {
            let mut log = log.borrow_mut();
            log.frames.push((Instant::now(), window.is_window_active()));
            if log.display.is_none() {
                log.display = Some(json!({
                    "refresh_hz": window.refresh_interval(cx).map(|t| 1.0 / t.as_secs_f64()),
                    "scale_factor": window.scale_factor(),
                    "width_px": f32::from(window.viewport_size().width),
                    "height_px": f32::from(window.viewport_size().height),
                }));
            }
        });
        if self.scroll.get() != Scroll::None {
            window.request_animation_frame();
        }
    }
}

async fn run(
    options: &BenchOptions,
    process_start: Instant,
    log: &Rc<RefCell<Log>>,
    scroll: &Rc<Cell<Scroll>>,
    workspace: &WeakEntity<Workspace>,
    cx: &mut AsyncApp,
) -> Value {
    let phase = Duration::from_secs_f64(options.seconds);
    let executor = cx.background_executor().clone();
    let timer = |duration| executor.timer(duration);
    while log.borrow().frames.is_empty() {
        timer(Duration::from_millis(10)).await;
    }
    let startup_ms = ms(log.borrow().frames[0].0 - process_start);
    timer(Duration::from_secs(1)).await;

    let mut phases = serde_json::Map::new();
    let window = workspace
        .update(cx, |_, cx| cx.windows().first().copied())
        .ok()
        .flatten();
    let draw_snapshot = |cx: &mut AsyncApp| {
        window.and_then(|window| {
            window
                .update(cx, |_, window, _| {
                    window.frame_duration_snapshot().draw_duration_histogram
                })
                .ok()
        })
    };

    // 1. The library, scrolled on every frame.
    let before = draw_snapshot(cx);
    let start = Instant::now();
    scroll.set(Scroll::Library);
    workspace.update(cx, |_, cx| cx.notify()).ok();
    timer(phase).await;
    scroll.set(Scroll::None);
    let after = draw_snapshot(cx);
    phases.insert(
        "library_scroll".into(),
        frame_report(&log.borrow(), start, Instant::now(), before, after),
    );

    // 2. The first paper with a PDF opens.
    let opened_at = Instant::now();
    let opened = workspace
        .update(cx, |workspace, cx| workspace.open_nth_pdf(0, cx))
        .unwrap_or(false);
    let mut first_page = None;
    while opened_at.elapsed() < phase {
        timer(Duration::from_millis(5)).await;
        let ready = workspace
            .update(cx, |workspace, cx| workspace.front_first_page_at(cx))
            .ok()
            .flatten();
        if let Some(ready) = ready {
            // The page is on screen in the first frame after its bitmap.
            timer(Duration::from_millis(50)).await;
            first_page = log
                .borrow()
                .frames
                .iter()
                .map(|frame| frame.0)
                .find(|at| *at >= ready);
            break;
        }
    }
    timer(phase.saturating_sub(opened_at.elapsed())).await;
    phases.insert(
        "open".into(),
        json!({
            "opened": opened,
            "first_page_ms": first_page.map(|at| ms(at - opened_at)),
        }),
    );

    // 3. The reader, scrolled on every frame.
    let before = draw_snapshot(cx);
    let start = Instant::now();
    scroll.set(Scroll::Reader);
    workspace.update(cx, |_, cx| cx.notify()).ok();
    timer(phase).await;
    scroll.set(Scroll::None);
    let after = draw_snapshot(cx);
    let pages = workspace
        .update(cx, |workspace, cx| workspace.front_page(cx))
        .ok()
        .flatten();
    let mut report = frame_report(&log.borrow(), start, Instant::now(), before, after);
    report["reached_page"] = json!(pages.map(|page| page + 1));
    phases.insert("reader_scroll".into(), report);

    // 4. Three papers open.
    for nth in 1..3 {
        workspace
            .update(cx, |workspace, cx| workspace.open_nth_pdf(nth, cx))
            .ok();
        timer(Duration::from_millis(500)).await;
    }
    timer(phase).await;
    let tabs = workspace
        .update(cx, |workspace, _| workspace.tab_count())
        .unwrap_or(0);
    phases.insert(
        "three_open".into(),
        json!({ "tabs": tabs, "memory_mb": memory_mb() }),
    );

    let log = log.borrow();
    json!({
        "os": std::env::consts::OS,
        "arch": std::env::consts::ARCH,
        "debug_build": cfg!(debug_assertions),
        "seconds_per_phase": options.seconds,
        "display": log.display,
        // From the first statement of `main` to the first frame.
        "startup_ms": startup_ms,
        "phases": phases,
    })
}

/// Frame intervals and work for the frames between `start` and `end`.
fn frame_report(
    log: &Log,
    start: Instant,
    end: Instant,
    before: Option<Histogram<u64>>,
    after: Option<Histogram<u64>>,
) -> Value {
    let frames: Vec<(Instant, bool)> = log
        .frames
        .iter()
        .copied()
        .filter(|(at, _)| *at >= start + WARM_UP && *at <= end)
        .collect();
    let intervals: Vec<f64> = frames
        .windows(2)
        .map(|pair| ms(pair[1].0 - pair[0].0))
        .collect();
    let seconds = match (frames.first(), frames.last()) {
        (Some(first), Some(last)) => (last.0 - first.0).as_secs_f64(),
        _ => 0.,
    };
    let work = match (before, after) {
        (Some(before), Some(after)) => draw_report(&before, &after),
        _ => Value::Null,
    };
    json!({
        "frames": frames.len(),
        "frames_while_not_active": frames.iter().filter(|(_, active)| !active).count(),
        "fps": if seconds > 0. { intervals.len() as f64 / seconds } else { 0. },
        "interval_ms": {
            "p50": percentile(&intervals, 50.),
            "p95": percentile(&intervals, 95.),
            "p99": percentile(&intervals, 99.),
            "max": percentile(&intervals, 100.),
        },
        "draw_ms": work,
    })
}

/// Work per frame from two snapshots of GPUI's draw-duration histogram
/// (nanoseconds): the frames drawn between them.
fn draw_report(before: &Histogram<u64>, after: &Histogram<u64>) -> Value {
    let mut frames = after.clone();
    if frames.subtract(before).is_err() || frames.is_empty() {
        return Value::Null;
    }
    let quantile = |q: f64| frames.value_at_quantile(q) as f64 / 1e6;
    json!({
        "frames": frames.len(),
        "p50": quantile(0.5),
        "p95": quantile(0.95),
        "p99": quantile(0.99),
        "max": frames.max() as f64 / 1e6,
        "over_120fps_budget": frames.count_between(BUDGET_120_NS + 1, u64::MAX),
    })
}

fn ms(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1000.
}

/// The value that `percent` of the values are at or below (nearest rank).
fn percentile(values: &[f64], percent: f64) -> Option<f64> {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let rank = (percent / 100. * sorted.len() as f64).ceil() as usize;
    sorted.get(rank.clamp(1, sorted.len().max(1)) - 1).copied()
}

fn memory_mb() -> Option<f64> {
    let pid = sysinfo::get_current_pid().ok()?;
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        ProcessRefreshKind::new().with_memory(),
    );
    system
        .process(pid)
        .map(|process| process.memory() as f64 / 1e6)
}
