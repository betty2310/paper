//! PDF pages, outline, and links through PDFium, for the Rust app.
//!
//! PDFium is not thread safe, so one worker thread owns the library and every
//! open document. [`Pdf`] is a handle that any thread can clone: each call
//! sends a request to the worker and blocks until the answer comes back, so
//! call it from a background task, never from the UI thread.
//!
//! Geometry is in PDF user space (points, origin at the bottom left of the
//! crop box), the space the annotation table stores. The UI converts points
//! to pixels only when it paints.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::thread;

use pdfium_render::prelude::*;

pub mod text;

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

enum Source {
    File(PathBuf),
    Snapshot(Arc<[u8]>),
}

enum Request {
    Open(Source, mpsc::Sender<Result<(DocumentId, Vec<PageSize>)>>),
    Render {
        document: DocumentId,
        page: usize,
        width: u32,
        height: u32,
        reply: mpsc::Sender<Result<Bitmap>>,
    },
    RenderRegion {
        document: DocumentId,
        page: usize,
        region: Rect,
        width: u32,
        height: u32,
        reply: mpsc::Sender<Result<Bitmap>>,
    },
    Outline(DocumentId, mpsc::Sender<Result<Vec<OutlineItem>>>),
    Links(DocumentId, usize, mpsc::Sender<Result<Vec<Link>>>),
    Text(DocumentId, usize, mpsc::Sender<Result<Vec<TextChar>>>),
    Close(DocumentId),
}

/// A handle to the PDFium worker thread.
#[derive(Clone)]
pub struct Pdf {
    requests: mpsc::Sender<Request>,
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
        Ok(Pdf { requests })
    }

    /// Opens a PDF and returns its id and the size of each page.
    pub fn open(&self, path: &Path) -> Result<(DocumentId, Vec<PageSize>)> {
        self.ask(|reply| Request::Open(Source::File(path.to_path_buf()), reply))
    }

    /// Keep a compiler's output stable while PDFium reads pages lazily.
    pub fn open_snapshot(&self, bytes: Arc<[u8]>) -> Result<(DocumentId, Vec<PageSize>)> {
        self.ask(|reply| Request::Open(Source::Snapshot(bytes), reply))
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
        self.ask(|reply| Request::Render {
            document,
            page,
            width,
            height,
            reply,
        })
    }

    /// Renders the part of a page inside `region` (PDF user space) into a
    /// bitmap of exactly `width` × `height` pixels, such as a paper's first
    /// figure for its card.
    pub fn render_region(
        &self,
        document: DocumentId,
        page: usize,
        region: Rect,
        width: u32,
        height: u32,
    ) -> Result<Bitmap> {
        self.ask(|reply| Request::RenderRegion {
            document,
            page,
            region,
            width,
            height,
            reply,
        })
    }

    pub fn outline(&self, document: DocumentId) -> Result<Vec<OutlineItem>> {
        self.ask(|reply| Request::Outline(document, reply))
    }

    pub fn links(&self, document: DocumentId, page: usize) -> Result<Vec<Link>> {
        self.ask(|reply| Request::Links(document, page, reply))
    }

    /// The characters of a page, for selection, copy, and highlights.
    pub fn text(&self, document: DocumentId, page: usize) -> Result<Vec<TextChar>> {
        self.ask(|reply| Request::Text(document, page, reply))
    }

    pub fn close(&self, document: DocumentId) {
        let _ = self.requests.send(Request::Close(document));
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
                width,
                height,
                reply,
            } => {
                let _ = reply.send(with_page(&documents, document, page, |page| {
                    render(page, width, height, PdfColor::new(0, 0, 0, 0))
                }));
            }
            Request::RenderRegion {
                document,
                page,
                region,
                width,
                height,
                reply,
            } => {
                let _ = reply.send(with_page(&documents, document, page, |page| {
                    render_region(page, region, width, height)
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
    f: impl FnOnce(&PdfPage<'_>) -> Result<T>,
) -> Result<T> {
    let document = documents.get(&document).ok_or_else(|| unknown(document))?;
    let index = PdfPageIndex::try_from(index).map_err(|_| PdfError(format!("no page {index}")))?;
    let page = document.pages().get(index)?;
    f(&page)
}

fn render(page: &PdfPage<'_>, width: u32, height: u32, clear: PdfColor) -> Result<Bitmap> {
    let config = PdfRenderConfig::new()
        .set_target_size(width.max(1) as i32, height.max(1) as i32)
        .set_format(PdfBitmapFormat::BGRA)
        // pdfium-render asks PDFium for RGBA unless told not to.
        .set_reverse_byte_order(false)
        .set_clear_color(clear)
        .render_form_data(true)
        .render_annotations(true);
    let bitmap = page.render_with_config(&config)?;
    Ok(Bitmap {
        width: bitmap.width() as u32,
        height: bitmap.height() as u32,
        bgra: bitmap.as_raw_bytes(),
    })
}

/// Renders the whole page at the scale that makes `region` `width` pixels
/// wide, then cuts the region out. Pixel rows run from the top of the page.
fn render_region(page: &PdfPage<'_>, region: Rect, width: u32, height: u32) -> Result<Bitmap> {
    let (region_width, region_height) = (region.right - region.left, region.top - region.bottom);
    if region_width <= 0. || region_height <= 0. || width == 0 || height == 0 {
        return Err(PdfError(format!("empty region {region:?}")));
    }
    let (scale_x, scale_y) = (width as f32 / region_width, height as f32 / region_height);
    let page_width = (page.width().value * scale_x).round() as u32;
    let page_height = (page.height().value * scale_y).round() as u32;
    let full = render(page, page_width, page_height, PdfColor::WHITE)?;
    let left = ((region.left * scale_x).round() as u32).min(full.width.saturating_sub(width));
    let top = (((page.height().value - region.top) * scale_y).round() as u32)
        .min(full.height.saturating_sub(height));
    let (width, height) = (width.min(full.width), height.min(full.height));
    let mut bgra = Vec::with_capacity((width * height * 4) as usize);
    for row in top..top + height {
        let start = ((row * full.width + left) * 4) as usize;
        bgra.extend_from_slice(&full.bgra[start..start + (width * 4) as usize]);
    }
    Ok(Bitmap {
        width,
        height,
        bgra,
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

fn text(page: &PdfPage<'_>) -> Result<Vec<TextChar>> {
    let text = page.text()?;
    let chars = text.chars();
    Ok(chars
        .iter()
        .filter_map(|char| {
            let ch = char.unicode_char()?;
            let generated = char.is_generated().unwrap_or(false);
            let rect = (!generated)
                .then(|| char.loose_bounds().ok().map(rect))
                .flatten()
                .filter(|area| area.right > area.left && area.top > area.bottom);
            Some(TextChar { ch, rect })
        })
        .collect())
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
