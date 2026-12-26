//! A compiler may truncate the current file or replace it with another one.
//! Only switch readers after PDFium opens a complete, independent snapshot.

use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

use gpui_kit::*;
use paper_pdf::{DocumentId, OutlineItem, PageSize, Pdf};

use super::{Pane, Pin, Reader, State};

pub enum Source {
    File(String),
    /// A document's library copy, read into memory: a refresh renames a new
    /// copy over the file while the tab shows it, which Windows refuses for
    /// a file PDFium holds open.
    Copy(String),
    Live(Revision),
}

/// A document PDFium holds open. It closes with the last reader or
/// revision that shows it.
pub struct OpenDocument {
    pdf: Pdf,
    pub(super) id: DocumentId,
}

impl OpenDocument {
    pub(super) fn new(pdf: Pdf, id: DocumentId) -> Arc<Self> {
        Arc::new(Self { pdf, id })
    }
}

impl Drop for OpenDocument {
    fn drop(&mut self) {
        self.pdf.close(self.id);
    }
}

/// An open document to show in a reader. Two panes can share one.
#[derive(Clone)]
pub struct Revision {
    /// The file's bytes, or `None` when PDFium reads the library's file.
    pub(super) bytes: Option<Arc<[u8]>>,
    pub(super) document: Arc<OpenDocument>,
    sizes: Vec<PageSize>,
    outline: Vec<OutlineItem>,
}

impl Revision {
    pub fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
        let meta = path.metadata().ok()?;
        Some((meta.modified().ok()?, meta.len()))
    }

    pub fn read(path: &Path, pdf: Pdf) -> Option<Self> {
        let bytes = std::fs::read(path).ok()?;
        // PDFium can repair a truncated file. Do not show an intermediate
        // repair while the compiler is still writing the cross-reference table.
        if !bytes.trim_ascii_end().ends_with(b"%%EOF") {
            return None;
        }
        let bytes: Arc<[u8]> = bytes.into();
        let (document, sizes) = pdf.open_snapshot(bytes.clone()).ok()?;
        let outline = pdf.outline(document).unwrap_or_default();
        let revision = Self {
            bytes: Some(bytes),
            document: OpenDocument::new(pdf, document),
            sizes,
            outline,
        };
        (!revision.sizes.is_empty()).then_some(revision)
    }
}

impl Reader {
    /// A fresh entity keeps late page, search and thumbnail results from
    /// the previous revision out of the new one.
    pub fn revised(&mut self, mut revision: Revision, cx: &mut Context<Self>) -> Self {
        // The new reader copies the annotations.
        self.finish_text();
        let document = revision.document.id;
        let sizes = std::mem::take(&mut revision.sizes);
        let outline = std::mem::take(&mut revision.outline);
        let mut reader = Self::new(
            self.pdf.clone(),
            self.engine.clone(),
            self.item_id.clone(),
            self.attachment_id.clone(),
            self.title.clone(),
            Source::Live(revision),
            None,
            cx,
        );
        let mut top = self.list.logical_scroll_top();
        if top.item_ix >= sizes.len() {
            top.item_ix = sizes.len() - 1;
            top.offset_in_item = px(0.);
        }
        reader.zoom = self.zoom;
        reader.zoom_alone = self.zoom_alone;
        reader.pane = self.pane;
        reader.width = self.width;
        reader.device = self.device;
        reader.scroll_x.set(self.scroll_x.get());
        reader.annotations = self.annotations.clone();
        reader.pins = self.pins.iter().map(Pin::revised).collect();
        reader.saved_pins = self.saved_pins.clone();
        reader.next_pin = self.next_pin;
        reader.list.reset(sizes.len());
        reader.list.scroll_to(top);
        reader.state = State::Open {
            document,
            sizes,
            outline,
        };
        reader
    }

    /// The PDF as it is open now, for `duplicate`. `None` until it is open.
    pub fn shown(&self) -> Option<Revision> {
        let State::Open { sizes, outline, .. } = &self.state else {
            return None;
        };
        Some(Revision {
            bytes: self.bytes.clone(),
            document: self.document.clone()?,
            sizes: sizes.clone(),
            outline: outline.clone(),
        })
    }

    /// A second reader of the PDF this one shows, at the same place, for the
    /// other pane of a split.
    pub fn duplicate(&mut self, shown: Revision, cx: &mut Context<Self>) -> Self {
        let mut reader = self.revised(shown, cx);
        // It is not in a pane yet.
        reader.pane = Pane::default();
        reader.texts = self.texts.clone();
        reader.links = self.links.clone();
        reader.printed = self.printed.clone();
        reader
    }
}
