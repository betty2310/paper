//! On macOS, PDFKit draws the pages, so they look as they do in Preview:
//! PDFium puts less ink on the same glyphs. PDFium still reads the page
//! sizes, text, links, and outline, and draws a document that PDFKit
//! cannot open and a page that PDFKit sizes differently.
//!
//! PDFKit does not say that a page can draw on any thread, so one worker
//! thread owns PDFKit and its documents, as for PDFium. A request for a
//! document waits behind the request that opens it, so `open` does not
//! wait for PDFKit.

use std::collections::HashMap;
use std::sync::mpsc;
use std::thread;

use objc2::AnyThread as _;
use objc2::rc::{Retained, autoreleasepool};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGColorSpace, CGContext, CGImageAlphaInfo, CGImageByteOrderInfo,
    kCGColorSpaceSRGB,
};
use objc2_foundation::{NSData, NSString, NSURL};
use objc2_pdf_kit::{PDFDisplayBox, PDFDocument};

use crate::{Area, Bitmap, DocumentId, PageSize, Renderer, Source};

enum Request {
    Open(DocumentId, Source, Vec<PageSize>),
    Render {
        document: DocumentId,
        page: usize,
        size: (u32, u32),
        area: Area,
        reply: mpsc::Sender<Option<Bitmap>>,
    },
    Close(DocumentId),
}

/// A handle to the PDFKit worker thread.
#[derive(Clone)]
pub(crate) struct Kit {
    requests: mpsc::Sender<Request>,
}

impl Kit {
    pub(crate) fn start() -> std::io::Result<Kit> {
        let (requests, receiver) = mpsc::channel();
        thread::Builder::new()
            .name("pdfkit".into())
            .spawn(move || serve(receiver))?;
        Ok(Kit { requests })
    }

    /// Opens the document PDFium opened as `document`, with PDFium's page
    /// sizes.
    pub(crate) fn open(&self, document: DocumentId, source: Source, sizes: Vec<PageSize>) {
        let _ = self.requests.send(Request::Open(document, source, sizes));
    }

    /// Draws `area` of the page at `size` pixels, as PDFium does, or
    /// `None` when PDFKit does not have the document.
    pub(crate) fn render(
        &self,
        document: DocumentId,
        page: usize,
        size: (u32, u32),
        area: Area,
    ) -> Option<Bitmap> {
        let (reply, answer) = mpsc::channel();
        self.requests
            .send(Request::Render {
                document,
                page,
                size,
                area,
                reply,
            })
            .ok()?;
        answer.recv().ok().flatten()
    }

    pub(crate) fn close(&self, document: DocumentId) {
        let _ = self.requests.send(Request::Close(document));
    }
}

struct Document {
    pdf: Retained<PDFDocument>,
    sizes: Vec<PageSize>,
}

fn serve(requests: mpsc::Receiver<Request>) {
    let mut documents: HashMap<DocumentId, Document> = HashMap::new();
    for request in requests {
        autoreleasepool(|_| match request {
            Request::Open(id, source, sizes) => {
                if let Some(pdf) = open(&source, sizes.len()) {
                    documents.insert(id, Document { pdf, sizes });
                }
            }
            Request::Render {
                document,
                page,
                size,
                area,
                reply,
            } => {
                let bitmap = documents
                    .get(&document)
                    .and_then(|document| render(document, page, size, area));
                let _ = reply.send(bitmap);
            }
            Request::Close(id) => {
                documents.remove(&id);
            }
        });
    }
}

/// The document, or `None` when PDFKit cannot open it, when it is locked,
/// or when it has another number of pages than PDFium found.
fn open(source: &Source, pages: usize) -> Option<Retained<PDFDocument>> {
    // SAFETY: plain PDFKit calls on the thread that owns the document.
    unsafe {
        let pdf = match source {
            Source::File(path) => {
                let url = NSURL::fileURLWithPath(&NSString::from_str(path.to_str()?));
                PDFDocument::initWithURL(PDFDocument::alloc(), &url)
            }
            Source::Snapshot(bytes) => {
                PDFDocument::initWithData(PDFDocument::alloc(), &NSData::with_bytes(bytes))
            }
        }?;
        (!pdf.isLocked() && pdf.pageCount() == pages).then_some(pdf)
    }
}

/// Draws the page scaled to `size` pixels, shifted so that `area` fills
/// the bitmap, on transparency. `None` when PDFKit sizes the page other
/// than PDFium, which places the text, the links, and the highlights.
fn render(document: &Document, page: usize, size: (u32, u32), area: Area) -> Option<Bitmap> {
    let points = document.sizes.get(page)?;
    let (width, height) = (area.width as usize, area.height as usize);
    let mut bgra = vec![0u8; width * height * 4];
    // SAFETY: the context draws into `bgra`, which outlives it and holds
    // `height` rows of `width × 4` bytes.
    unsafe {
        let page = document.pdf.pageAtIndex(page)?;
        let bounds = page.boundsForBox(PDFDisplayBox::CropBox).size;
        let (shown_width, shown_height) = match page.rotation() % 180 {
            0 => (bounds.width, bounds.height),
            _ => (bounds.height, bounds.width),
        };
        if (shown_width as f32 - points.width).abs() > 0.5
            || (shown_height as f32 - points.height).abs() > 0.5
        {
            return None;
        }
        let space = CGColorSpace::with_name(Some(kCGColorSpaceSRGB));
        let context = CGBitmapContextCreate(
            bgra.as_mut_ptr().cast(),
            width,
            height,
            8,
            width * 4,
            space.as_deref(),
            CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0,
        )?;
        // Core Graphics counts rows from the bottom.
        let bottom = size.1 - area.y - area.height;
        CGContext::translate_ctm(Some(&context), -f64::from(area.x), -f64::from(bottom));
        CGContext::scale_ctm(
            Some(&context),
            f64::from(size.0) / f64::from(points.width),
            f64::from(size.1) / f64::from(points.height),
        );
        page.drawWithBox_toContext(PDFDisplayBox::CropBox, &context);
    }
    // Core Graphics multiplies the color by alpha, and `Bitmap` does not.
    for pixel in bgra.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        if alpha != 0 && alpha != 255 {
            for channel in &mut pixel[..3] {
                *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
    Some(Bitmap {
        width: area.width,
        height: area.height,
        bgra,
        renderer: Renderer::PdfKit,
    })
}
