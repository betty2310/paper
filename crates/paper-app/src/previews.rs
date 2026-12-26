//! The pictures on the library cards: each paper's first figure, or the top
//! of its first page when the engine finds no figure.
//!
//! Paper 0.12.0 and older used the same cache:
//! `cache/previews/<attachment id>.png` holds the figure, and an empty
//! `<attachment id>.none` says the PDF has none. This app adds
//! `<attachment id>.top.png` for the top of the first page, and writes
//! `FIGURE_SEARCH` into `.none`. A figure is never made again. A paper
//! whose `.none` came from an older figure search is searched once more,
//! so a picture costs its PDF one read per figure search version.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui_kit::*;
use paper_engine::Engine;
use paper_pdf::{Area, PageSize, Pdf, Rect};

/// The shape of the top of a first page, for a paper without a figure.
const PAGE_TOP_SHAPE: f32 = 1.3;
/// The longer side of a cached picture, and the most pixels per point it is
/// drawn at. Paper 0.12.0 and older cached at the same size.
const CACHE_PIXELS: f32 = 720.;
const CACHE_MAX_SCALE: f32 = 4.;
/// Pictures are kept at most this tall in memory: more than the room a
/// sheet has for its figure on a 2x display.
const DISPLAY_HEIGHT: u32 = 360;
/// Pictures made or read at once.
const MAX_LOADING: usize = 2;
/// Decoded pictures kept in memory; the least recently drawn go first.
const MAX_IMAGES: usize = 120;
/// What `.none` holds when the current figure search found no figure.
/// Raise it when the search changes to find more figures, so papers that
/// show the top of their first page are searched again. 2: the search
/// reads eight pages and keeps captions whole.
const FIGURE_SEARCH: &[u8] = b"2";

pub struct Previews {
    dir: PathBuf,
    engine: Arc<Engine>,
    pdf: Option<Pdf>,
    images: HashMap<String, (Arc<RenderImage>, u64)>,
    loading: HashSet<String>,
    failed: HashSet<String>,
    /// Counts `picture` calls, for the least recently used order.
    clock: u64,
}

impl Previews {
    pub fn new(engine: Arc<Engine>, pdf: Option<Pdf>) -> Self {
        Self {
            dir: engine.library_path().join("cache").join("previews"),
            engine,
            pdf,
            images: HashMap::new(),
            loading: HashSet::new(),
            failed: HashSet::new(),
            clock: 0,
        }
    }

    /// The picture for a card on screen, or `None` while it loads. Starts
    /// loading it when needed.
    pub fn picture(
        &mut self,
        attachment_id: &str,
        cx: &mut Context<Self>,
    ) -> Option<Arc<RenderImage>> {
        self.clock += 1;
        if let Some((image, used)) = self.images.get_mut(attachment_id) {
            *used = self.clock;
            return Some(image.clone());
        }
        if self.pdf.is_some()
            && self.loading.len() < MAX_LOADING
            && !self.loading.contains(attachment_id)
            && !self.failed.contains(attachment_id)
        {
            self.load(attachment_id.to_string(), cx);
        }
        None
    }

    /// Drops the picture of a PDF whose copy changed, such as a draft
    /// compiled again, so the card shows the new one.
    pub fn forget(&mut self, attachment_id: &str, cx: &mut Context<Self>) {
        for name in [".png", ".top.png", ".none"] {
            std::fs::remove_file(self.dir.join(format!("{attachment_id}{name}"))).ok();
        }
        self.failed.remove(attachment_id);
        if let Some((image, _)) = self.images.remove(attachment_id) {
            cx.drop_image(image, None);
        }
        cx.notify();
    }

    fn load(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(pdf) = self.pdf.clone() else {
            return;
        };
        self.loading.insert(id.clone());
        let (dir, engine) = (self.dir.clone(), self.engine.clone());
        cx.spawn(async move |this, cx| {
            let job_id = id.clone();
            let loaded = cx
                .background_executor()
                .spawn(async move { make_picture(&dir, &engine, &pdf, &job_id).await })
                .await;
            this.update(cx, |previews, cx| {
                previews.loading.remove(&id);
                match loaded {
                    Ok(image) => {
                        previews.images.insert(id, (image, previews.clock));
                        previews.forget_old_images(cx);
                    }
                    Err(error) => {
                        eprintln!("paper-app: no picture for {id}: {error}");
                        previews.failed.insert(id);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn forget_old_images(&mut self, cx: &mut App) {
        while self.images.len() > MAX_IMAGES {
            let Some(oldest) = self
                .images
                .iter()
                .min_by_key(|(_, (_, used))| *used)
                .map(|(id, _)| id.clone())
            else {
                break;
            };
            if let Some((image, _)) = self.images.remove(&oldest) {
                cx.drop_image(image, None);
            }
        }
    }
}

/// Reads the cached picture, or makes and caches it. Returns the picture at
/// display size. Slow: runs on a background thread.
async fn make_picture(
    dir: &Path,
    engine: &Engine,
    pdf: &Pdf,
    id: &str,
) -> Result<Arc<RenderImage>, String> {
    let figure_png = dir.join(format!("{id}.png"));
    let top_png = dir.join(format!("{id}.top.png"));
    let none = dir.join(format!("{id}.none"));
    if let Ok(image) = image::open(&figure_png) {
        return Ok(display_image(image.to_rgba8()));
    }
    let searched = std::fs::read(&none).is_ok_and(|search| search == FIGURE_SEARCH);
    if searched && let Ok(image) = image::open(&top_png) {
        return Ok(display_image(image.to_rgba8()));
    }
    std::fs::create_dir_all(dir).map_err(|error| error.to_string())?;
    let figure = if searched {
        None
    } else {
        engine
            .first_figure(id)
            .await
            .map_err(|error| error.to_string())?
    };
    let rgba = match figure {
        Some(figure) => {
            let region = Rect {
                left: figure.rect.x0 as f32,
                bottom: figure.rect.y0 as f32,
                right: figure.rect.x1 as f32,
                top: figure.rect.y1 as f32,
            };
            let page = figure.page_index.max(0) as usize;
            let rgba = render_picture(engine, pdf, id, Some((page, region)))?;
            rgba.save(&figure_png).map_err(|error| error.to_string())?;
            // The figure replaces the top of the page an older search drew.
            std::fs::remove_file(&top_png).ok();
            std::fs::remove_file(&none).ok();
            rgba
        }
        None => {
            let rgba = match image::open(&top_png) {
                Ok(image) => image.to_rgba8(),
                Err(_) => {
                    let rgba = render_picture(engine, pdf, id, None)?;
                    rgba.save(&top_png).map_err(|error| error.to_string())?;
                    rgba
                }
            };
            std::fs::write(&none, FIGURE_SEARCH).map_err(|error| error.to_string())?;
            rgba
        }
    };
    Ok(display_image(rgba))
}

/// Renders the figure, given as a page and a region on it, or the top of
/// the first page when there is no figure.
fn render_picture(
    engine: &Engine,
    pdf: &Pdf,
    id: &str,
    figure: Option<(usize, Rect)>,
) -> Result<image::RgbaImage, String> {
    let path = engine
        .attachment_file(id)
        .map_err(|error| error.to_string())?
        .path;
    let (document, sizes) = pdf
        .open(Path::new(&path))
        .map_err(|error| error.to_string())?;
    let picture = match (figure, sizes.first()) {
        (Some((page, region)), _) => match sizes.get(page) {
            Some(size) => render_cached(pdf, document, page, *size, region),
            None => Err(format!("the PDF has no page {page}")),
        },
        (None, Some(page)) => {
            let height = (page.width / PAGE_TOP_SHAPE).min(page.height);
            let region = Rect {
                left: 0.,
                bottom: page.height - height,
                right: page.width,
                top: page.height,
            };
            render_cached(pdf, document, 0, *page, region)
        }
        (None, None) => Err("the PDF has no pages".to_string()),
    };
    pdf.close(document);
    picture
}

/// Renders a region at the cache's size, on white, as RGBA for the PNG.
fn render_cached(
    pdf: &Pdf,
    document: paper_pdf::DocumentId,
    page: usize,
    size: PageSize,
    region: Rect,
) -> Result<image::RgbaImage, String> {
    let (width, height) = (region.right - region.left, region.top - region.bottom);
    if width <= 0. || height <= 0. {
        return Err(format!("empty figure region {region:?}"));
    }
    let scale = (CACHE_PIXELS / width.max(height)).min(CACHE_MAX_SCALE);
    let pixels = |points: f32| (points * scale).round().max(0.) as u32;
    let (page_width, page_height) = (pixels(size.width).max(1), pixels(size.height).max(1));
    let (x, y) = (pixels(region.left), pixels(size.height - region.top));
    let (x, y) = (x.min(page_width - 1), y.min(page_height - 1));
    let area = Area {
        x,
        y,
        width: pixels(width).clamp(1, page_width - x),
        height: pixels(height).clamp(1, page_height - y),
    };
    let bitmap = pdf
        .render_region(document, page, page_width, page_height, area)
        .map_err(|error| error.to_string())?;
    let mut rgba = bitmap.bgra;
    // The page is transparent where it has no ink; a card shows it on white.
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        for channel in &mut pixel[..3] {
            *channel = (255 - (255 - u32::from(*channel)) * alpha / 255) as u8;
        }
        pixel[3] = 255;
    }
    swap_red_blue(&mut rgba);
    image::RgbaImage::from_raw(bitmap.width, bitmap.height, rgba)
        .ok_or_else(|| "PDFium returned a short bitmap".to_string())
}

/// Scales a picture down to display size and hands it to GPUI as BGRA.
fn display_image(rgba: image::RgbaImage) -> Arc<RenderImage> {
    let rgba = if rgba.height() > DISPLAY_HEIGHT {
        let width = (rgba.width() as f32 * DISPLAY_HEIGHT as f32 / rgba.height() as f32)
            .round()
            .max(1.) as u32;
        image::imageops::resize(
            &rgba,
            width,
            DISPLAY_HEIGHT,
            image::imageops::FilterType::Triangle,
        )
    } else {
        rgba
    };
    let (width, height) = rgba.dimensions();
    let mut bgra = rgba.into_raw();
    swap_red_blue(&mut bgra);
    let buffer = image::RgbaImage::from_raw(width, height, bgra).expect("same size");
    Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]))
}

fn swap_red_blue(pixels: &mut [u8]) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
}
