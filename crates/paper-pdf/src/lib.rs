//! PDF pages, outline, and links through PDFium, for the Rust app.
//!
//! PDFium is not thread safe, so one worker thread owns the library and every
//! open document. [`Pdf`] is a handle that any thread can clone: each call
//! sends a request to the worker and blocks until the answer comes back, so
//! call it from a background task, never from the UI thread.
//!
//! On macOS, PDFKit draws the pages on its own worker thread (see `kit`).
//!
//! Geometry is in PDF user space (points, origin at the bottom left of the
//! crop box), the space the annotation table stores. The UI converts points
//! to pixels only when it paints.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::thread;

use pdfium_render::prelude::*;

mod formula;
#[cfg(target_os = "macos")]
mod kit;
pub mod layout;
mod tex;
pub mod text;

pub use layout::{Font, Glyph, Layout};

/// A PDFium failure, or a request for a document or page that is not there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfError(pub String);

impl std::fmt::Display for PdfError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PdfError {}

impl From<PdfiumError> for PdfError {
    fn from(error: PdfiumError) -> Self {
        PdfError(error.to_string())
    }
}

pub type Result<T> = std::result::Result<T, PdfError>;

/// One open document, valid until [`Pdf::close`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DocumentId(u64);

/// A page's size in points, as it is shown (rotation applied).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageSize {
    pub width: f32,
    pub height: f32,
}

/// A rendered page or region: `width × height` pixels, 4 bytes each, BGRA
/// with straight (not premultiplied) alpha. GPUI's `RenderImage` takes this
/// order as is.
#[derive(Debug, Clone)]
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
    pub renderer: Renderer,
}

/// What drew a bitmap. PDFium puts less ink on glyphs than PDFKit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Renderer {
    Pdfium,
    /// macOS only.
    PdfKit,
}

/// A rectangle of pixels in a page bitmap, from its top left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// A rectangle in PDF user space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub left: f32,
    pub bottom: f32,
    pub right: f32,
    pub top: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LinkTarget {
    /// A place in the same document. Named destinations, which LaTeX's
    /// hyperref writes for equations, tables, figures, citations, and
    /// sections, resolve to this too.
    Page {
        /// 0 based.
        page: usize,
        /// The y coordinate (PDF user space) that goes at the top of the
        /// view, or `None` for the top of the page.
        top: Option<f32>,
    },
    Uri(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Link {
    pub rect: Rect,
    pub target: LinkTarget,
}

/// One character of a page's text, in PDFium's reading order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextChar {
    pub ch: char,
    /// The glyph's full box (font ascent to descent, origin to advance).
    /// `None` for a space or line break that PDFium adds between words and
    /// lines, which has no glyph on the page.
    pub rect: Option<Rect>,
}

/// One outline (bookmark) entry, flattened depth first.
#[derive(Debug, Clone, PartialEq)]
pub struct OutlineItem {
    pub title: String,
    /// 0 for a top level entry.
    pub depth: usize,
    pub page: Option<usize>,
}

#[derive(Clone)]
enum Source {
    File(PathBuf),
    Snapshot(Arc<[u8]>),
}

enum Request {
    Open(Source, mpsc::Sender<Result<(DocumentId, Vec<PageSize>)>>),
    Render {
        document: DocumentId,
        page: usize,
        size: (u32, u32),
        area: Area,
        reply: mpsc::Sender<Result<Bitmap>>,
    },
    Outline(DocumentId, mpsc::Sender<Result<Vec<OutlineItem>>>),
    Links(DocumentId, usize, mpsc::Sender<Result<Vec<Link>>>),
    Text(DocumentId, usize, mpsc::Sender<Result<Layout>>),
    Close(DocumentId),
}

/// A handle to the PDFium worker thread.
#[derive(Clone)]
pub struct Pdf {
    requests: mpsc::Sender<Request>,
    #[cfg(target_os = "macos")]
    kit: kit::Kit,
}

impl Pdf {
    /// Loads `libpdfium` from `library_dir` and starts the worker. Fails when
    /// the library is missing or cannot be loaded.
    pub fn start(library_dir: &Path) -> Result<Pdf> {
        let path = Pdfium::pdfium_platform_library_name_at_path(library_dir);
        let (requests, receiver) = mpsc::channel();
        let (ready, started) = mpsc::channel();
        thread::Builder::new()
            .name("pdfium".into())
            .spawn(move || match Pdfium::bind_to_library(&path) {
                Ok(bindings) => {
                    let _ = ready.send(Ok(()));
                    serve(Pdfium::new(bindings), receiver);
                }
                Err(error) => {
                    let _ = ready.send(Err(PdfError(format!(
                        "cannot load {}: {error}",
                        path.display()
                    ))));
                }
            })
            .map_err(|error| PdfError(error.to_string()))?;
        started
            .recv()
            .map_err(|_| PdfError("the PDFium worker stopped".into()))??;
        Ok(Pdf {
            requests,
            #[cfg(target_os = "macos")]
            kit: kit::Kit::start().map_err(|error| PdfError(error.to_string()))?,
        })
    }

    /// Opens a PDF and returns its id and the size of each page.
    pub fn open(&self, path: &Path) -> Result<(DocumentId, Vec<PageSize>)> {
        self.open_source(Source::File(path.to_path_buf()))
    }

    /// Keep a compiler's output stable while PDFium reads pages lazily.
    pub fn open_snapshot(&self, bytes: Arc<[u8]>) -> Result<(DocumentId, Vec<PageSize>)> {
        self.open_source(Source::Snapshot(bytes))
    }

    fn open_source(&self, source: Source) -> Result<(DocumentId, Vec<PageSize>)> {
        #[cfg(target_os = "macos")]
        let copy = source.clone();
        let (document, sizes) = self.ask(|reply| Request::Open(source, reply))?;
        #[cfg(target_os = "macos")]
        self.kit.open(document, copy, sizes.clone());
        Ok((document, sizes))
    }

    /// Renders a whole page into a bitmap of exactly `width` × `height`
    /// pixels. The caller picks the size so that the bitmap maps one to one
    /// onto the screen's pixels. Where the page has no ink the bitmap is
    /// transparent, so the reader can draw highlights under the text on a
    /// white page, as PDFKit's multiply blending looks.
    pub fn render(
        &self,
        document: DocumentId,
        page: usize,
        width: u32,
        height: u32,
    ) -> Result<Bitmap> {
        self.draw(document, page, width, height, None)
    }

    /// Renders only the pixels in `area` of the page drawn at `width` ×
    /// `height`, the same pixels as that part of [`Pdf::render`], and
    /// transparent where there is no ink. The rest of the page costs
    /// nothing, so the reader can draw the part of a huge page on screen,
    /// and a card a paper's first figure.
    pub fn render_region(
        &self,
        document: DocumentId,
        page: usize,
        width: u32,
        height: u32,
        area: Area,
    ) -> Result<Bitmap> {
        self.draw(document, page, width, height, Some(area))
    }

    /// PDFKit draws when it has the document, and PDFium otherwise.
    fn draw(
        &self,
        document: DocumentId,
        page: usize,
        width: u32,
        height: u32,
        area: Option<Area>,
    ) -> Result<Bitmap> {
        let size = (width.max(1), height.max(1));
        let area = area.unwrap_or(Area {
            x: 0,
            y: 0,
            width: size.0,
            height: size.1,
        });
        if area.width == 0
            || area.height == 0
            || area.x + area.width > size.0
            || area.y + area.height > size.1
        {
            return Err(PdfError(format!(
                "area {area:?} is not inside the page's {} × {} pixels",
                size.0, size.1
            )));
        }
        #[cfg(target_os = "macos")]
        if let Some(bitmap) = self.kit.render(document, page, size, area) {
            return Ok(bitmap);
        }
        self.ask(|reply| Request::Render {
            document,
            page,
            size,
            area,
            reply,
        })
    }

    pub fn outline(&self, document: DocumentId) -> Result<Vec<OutlineItem>> {
        self.ask(|reply| Request::Outline(document, reply))
    }

    pub fn links(&self, document: DocumentId, page: usize) -> Result<Vec<Link>> {
        self.ask(|reply| Request::Links(document, page, reply))
    }

    /// The text of a page in reading order, for selection, copy, search,
    /// and highlights.
    pub fn text(&self, document: DocumentId, page: usize) -> Result<Layout> {
        self.ask(|reply| Request::Text(document, page, reply))
    }

    pub fn close(&self, document: DocumentId) {
        let _ = self.requests.send(Request::Close(document));
        #[cfg(target_os = "macos")]
        self.kit.close(document);
    }

    fn ask<T>(&self, request: impl FnOnce(mpsc::Sender<Result<T>>) -> Request) -> Result<T> {
        let (reply, answer) = mpsc::channel();
        self.requests
            .send(request(reply))
            .map_err(|_| PdfError("the PDFium worker stopped".into()))?;
        answer
            .recv()
            .map_err(|_| PdfError("the PDFium worker stopped".into()))?
    }
}

/// The worker loop. It owns PDFium and the documents, and ends when every
/// [`Pdf`] handle is dropped.
fn serve(pdfium: Pdfium, requests: mpsc::Receiver<Request>) {
    let mut documents: HashMap<DocumentId, PdfDocument<'_>> = HashMap::new();
    let mut next_id = 0;
    for request in requests {
        match request {
            Request::Open(source, reply) => {
                let opened = match source {
                    Source::File(path) => pdfium.load_pdf_from_file(&path, None),
                    Source::Snapshot(bytes) => {
                        pdfium.load_pdf_from_reader(std::io::Cursor::new(bytes), None)
                    }
                }
                .map_err(PdfError::from)
                .map(|document| {
                    let sizes = document
                        .pages()
                        .iter()
                        .map(|page| PageSize {
                            width: page.width().value,
                            height: page.height().value,
                        })
                        .collect();
                    next_id += 1;
                    let id = DocumentId(next_id);
                    documents.insert(id, document);
                    (id, sizes)
                });
                let _ = reply.send(opened);
            }
            Request::Render {
                document,
                page,
                size,
                area,
                reply,
            } => {
                let _ = reply.send(with_page(&documents, document, page, |page| {
                    render(page, size, area)
                }));
            }
            Request::Outline(document, reply) => {
                let _ = reply.send(
                    documents
                        .get(&document)
                        .ok_or_else(|| unknown(document))
                        .map(outline),
                );
            }
            Request::Links(document, page, reply) => {
                let _ = reply.send(with_page(&documents, document, page, |page| {
                    Ok(links(page))
                }));
            }
            Request::Text(document, page, reply) => {
                let _ = reply.send(with_page(&documents, document, page, text));
            }
            Request::Close(document) => {
                documents.remove(&document);
            }
        }
    }
}

fn unknown(document: DocumentId) -> PdfError {
    PdfError(format!("no open document {}", document.0))
}

fn with_page<T>(
    documents: &HashMap<DocumentId, PdfDocument<'_>>,
    document: DocumentId,
    index: usize,
    f: impl FnOnce(&mut PdfPage<'_>) -> Result<T>,
) -> Result<T> {
    let document = documents.get(&document).ok_or_else(|| unknown(document))?;
    let index = PdfPageIndex::try_from(index).map_err(|_| PdfError(format!("no page {index}")))?;
    let mut page = document.pages().get(index)?;
    f(&mut page)
}

/// Draws `area` of the page at `size` pixels. PDFium draws the page
/// shifted so that the area's top left is the bitmap's, and skips what
/// falls outside, so a small area of a huge page is quick.
fn render(page: &PdfPage<'_>, size: (u32, u32), area: Area) -> Result<Bitmap> {
    let config = PdfRenderConfig::new()
        .set_target_size(size.0 as i32, size.1 as i32)
        .set_origin(-(area.x as i32), -(area.y as i32))
        .set_format(PdfBitmapFormat::BGRA)
        // pdfium-render asks PDFium for RGBA unless told not to.
        .set_reverse_byte_order(false)
        .set_clear_color(PdfColor::new(0, 0, 0, 0))
        .render_form_data(true)
        .render_annotations(true);
    let mut bitmap =
        PdfBitmap::empty(area.width as i32, area.height as i32, PdfBitmapFormat::BGRA)?;
    page.render_into_bitmap_with_config(&mut bitmap, &config)?;
    Ok(Bitmap {
        width: area.width,
        height: area.height,
        bgra: bitmap.as_raw_bytes(),
        renderer: Renderer::Pdfium,
    })
}

fn rect(rect: PdfRect) -> Rect {
    Rect {
        left: rect.left().value,
        bottom: rect.bottom().value,
        right: rect.right().value,
        top: rect.top().value,
    }
}

fn links(page: &PdfPage<'_>) -> Vec<Link> {
    page.links()
        .iter()
        .filter_map(|link| {
            let area = rect(link.rect().ok()?);
            // PDFium resolves a named destination when it reads the link.
            let target = match link.destination() {
                Some(destination) => place(&destination)?,
                None => match link.action()? {
                    PdfAction::Uri(uri) => LinkTarget::Uri(uri.uri().ok()?),
                    PdfAction::LocalDestination(action) => place(&action.destination().ok()?)?,
                    _ => return None,
                },
            };
            Some(Link { rect: area, target })
        })
        .collect()
}

/// The page of a destination and the height its view starts at, so a jump
/// lands on the equation or the table, not on the top of its page.
fn place(destination: &PdfDestination<'_>) -> Option<LinkTarget> {
    let page = destination.page_index().ok()? as usize;
    // A view PDFium cannot read still jumps, to the top of the page.
    let top = match destination.view_settings() {
        Ok(
            PdfDestinationViewSettings::SpecificCoordinatesAndZoom(_, top, _)
            | PdfDestinationViewSettings::FitPageHorizontallyToWindow(top)
            | PdfDestinationViewSettings::FitBoundsHorizontallyToWindow(top),
        ) => top.map(|y| y.value),
        Ok(PdfDestinationViewSettings::FitPageToRectangle(area)) => Some(area.top().value),
        _ => None,
    };
    Some(LinkTarget::Page { page, top })
}

// PDFium 8179 compares each text object with the previous five. It can
// discard an overlapping repeat before it decodes the text (Chromium
// 556790374). That check requires exactly equal font sizes. Give distinct
// positions the smallest possible size difference on the extraction page.
fn distinguish_repeats(objects: PdfPageObjectsIterator<'_>) {
    const LOOKBACK: usize = 5;
    let mut recent = std::collections::VecDeque::<(Rect, f32, f32)>::with_capacity(LOOKBACK);
    for object in objects {
        let text = match object {
            PdfPageObject::Text(text) => text,
            PdfPageObject::XObjectForm(form) => {
                distinguish_repeats(form.iter());
                continue;
            }
            _ => continue,
        };
        let Ok(bounds) = text.bounds() else { continue };
        let area = rect(bounds.to_rect());
        let width = area.right - area.left;
        let size = text.unscaled_font_size().value;
        let mut adjusted = size;
        for &(prev, original, used) in recent.iter().rev() {
            let dx = (area.left - prev.left).abs();
            if original != size
                || area.bottom != prev.bottom
                || area.top != prev.top
                || dx > width / 2.0
                || (width - (prev.right - prev.left)).abs() > 0.01
            {
                continue;
            }
            // Use PDFium's per-character tolerance (7% of an em) to keep
            // near-coincident impressions together for simulated bold.
            if dx <= 0.07 * (size * text.get_horizontal_scale()).abs() {
                adjusted = used;
                break;
            }
            adjusted = adjusted.max(used.next_up());
        }
        if adjusted != size
            && text
                .set_unscaled_font_size(PdfPoints::new(adjusted))
                .is_err()
        {
            adjusted = size;
        }
        if recent.len() == LOOKBACK {
            recent.pop_front();
        }
        recent.push_back((area, size, adjusted));
    }
}

fn text(page: &mut PdfPage<'_>) -> Result<Layout> {
    // Discard the temporary sizes when with_page closes this page. Never
    // regenerate content in the document used for rendering.
    page.set_content_regeneration_strategy(PdfPageContentRegenerationStrategy::Manual);
    distinguish_repeats(page.objects().iter());
    let text = page.text()?;
    let mut chars = Vec::new();
    let mut glyphs = Vec::new();
    // The code table of each character's font, when it is a TeX math font.
    let mut codes = Vec::new();
    // The first half of a character beyond U+FFFF, which PDFium gives as
    // two characters in the same place.
    let mut high = None;
    for char in text.chars().iter() {
        let value = char.unicode_value();
        let ch = match (value, high.take()) {
            (0xd800..=0xdbff, _) => {
                high = Some(value);
                continue;
            }
            (0xdc00..=0xdfff, Some(high)) => {
                char::from_u32(0x10000 + ((high - 0xd800) << 10) + (value - 0xdc00))
            }
            _ => char.unicode_char(),
        };
        let Some(ch) = ch else {
            continue;
        };
        // A letter in one of Unicode's math alphabets reads as the plain
        // letter, as the letters of TeX's math fonts do.
        let styled = (ch >= '\u{1d400}').then(|| tex::styled(ch)).flatten();
        let ch = styled.map_or(ch, |(plain, _)| plain);
        let generated = char.is_generated().unwrap_or(false);
        let rect = (!generated)
            .then(|| char.loose_bounds().ok().map(rect))
            .flatten()
            .filter(|area| area.right > area.left && area.top > area.bottom);
        let size = char.scaled_font_size().value;
        let turned = char.angle_degrees().is_ok_and(|angle| {
            let angle = angle.rem_euclid(360.);
            angle > 5. && angle < 355.
        });
        let name = char.font_name();
        let bold = matches!(
            char.font_weight(),
            Some(
                PdfFontWeight::Weight700Bold | PdfFontWeight::Weight800 | PdfFontWeight::Weight900
            )
        ) || name.to_ascii_lowercase().contains("bold");
        glyphs.push(Glyph {
            size,
            baseline: char
                .origin_y()
                .map_or(rect.map_or(0., |rect| rect.bottom), |y| y.value),
            // A turned character's size reads as 0.
            sideways: rect.is_some() && (turned || size < 0.5),
            font: styled.map_or_else(
                || {
                    tex::font(
                        &name,
                        char.font_is_fixed_pitch(),
                        bold,
                        char.font_is_italic(),
                    )
                },
                |(_, font)| font,
            ),
            ink: (!generated)
                .then(|| char.tight_bounds().ok().map(self::rect))
                .flatten(),
        });
        // Only codes below 128 and Adobe's private bracket pieces stand
        // for something else.
        let suspect = rect.is_some() && (ch.is_ascii() || ('\u{f8eb}'..='\u{f8fe}').contains(&ch));
        codes.push(suspect.then(|| tex::codes(&name)).flatten());
        chars.push(TextChar { ch, rect });
    }
    let raw_extension = tex::extension_gives_codes(
        chars
            .iter()
            .zip(&codes)
            .filter(|(_, codes)| **codes == Some(tex::Codes::Extension))
            .map(|(char, _)| char.ch),
    );
    for (char, codes) in chars.iter_mut().zip(codes) {
        if let Some(codes) = codes {
            char.ch = tex::symbol(codes, char.ch, raw_extension);
        }
    }
    Ok(Layout::with_rules(&chars, &glyphs, rules(page)))
}

/// The thin horizontal lines drawn on a page: the bars of fractions, the
/// roofs of roots, and the lines over and under parts of a formula.
fn rules(page: &PdfPage<'_>) -> Vec<Rect> {
    let mut rules = Vec::new();
    for object in page.objects().iter() {
        let (Some(path), Ok(bounds), Ok(matrix)) =
            (object.as_path_object(), object.bounds(), object.matrix())
        else {
            continue;
        };
        // PDFium's bounds of a stroked line reach the line's width past
        // its ends, which is as much as a full stop is from the end of a
        // root. They only tell which of a figure's many paths to look at;
        // the points the path is drawn through are exact.
        if bounds.width().value <= 1.5 || bounds.height().value >= 4. {
            continue;
        }
        let mut rule: Option<Rect> = None;
        for segment in path.segments().iter() {
            let (x, y) = matrix.apply_to_points(segment.x(), segment.y());
            let (x, y) = (x.value, y.value);
            let rect = rule.get_or_insert(Rect {
                left: x,
                bottom: y,
                right: x,
                top: y,
            });
            rect.left = rect.left.min(x);
            rect.right = rect.right.max(x);
            rect.bottom = rect.bottom.min(y);
            rect.top = rect.top.max(y);
        }
        rules.extend(
            rule.filter(|rule| rule.right - rule.left > 1.5 && rule.top - rule.bottom < 1.5),
        );
    }
    rules
}

fn outline(document: &PdfDocument<'_>) -> Vec<OutlineItem> {
    /// A cyclic or huge outline must not hang the worker.
    const MAX_ITEMS: usize = 10_000;
    const MAX_DEPTH: usize = 32;
    fn walk(bookmark: PdfBookmark<'_>, depth: usize, items: &mut Vec<OutlineItem>) {
        if items.len() >= MAX_ITEMS || depth > MAX_DEPTH {
            return;
        }
        let page = bookmark
            .destination()
            .and_then(|destination| destination.page_index().ok())
            .map(|index| index as usize);
        items.push(OutlineItem {
            title: bookmark.title().unwrap_or_default(),
            depth,
            page,
        });
        for child in bookmark.iter_direct_children() {
            walk(child, depth + 1, items);
        }
    }
    let mut items = Vec::new();
    // `root()` is the first top level entry, and `iter_siblings()` leaves it out.
    if let Some(root) = document.bookmarks().root() {
        let siblings = root.iter_siblings();
        walk(root, 0, &mut items);
        for top in siblings {
            walk(top, 0, &mut items);
        }
    }
    items
}
