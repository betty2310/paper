//! A compiler may truncate the current file or replace it with another one.
//! Only switch readers after PDFium opens a complete, independent snapshot.

use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

use gpui_kit::*;
use paper_pdf::{DocumentId, OutlineItem, PageSize, Pdf};

use super::{Reader, State};

pub enum Source {
    File(String),
    /// A document's library copy, read into memory: a refresh renames a new
    /// copy over the file while the tab shows it, which Windows refuses for
    /// a file PDFium holds open.
    Copy(String),
    Live(Revision),
}

pub struct Revision {
    pub(super) bytes: Arc<[u8]>,
    pdf: Pdf,
    document: DocumentId,
    sizes: Vec<PageSize>,
    outline: Vec<OutlineItem>,
}

impl Drop for Revision {
    fn drop(&mut self) {
        self.pdf.close(self.document);
    }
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
            bytes,
            pdf,
            document,
            sizes,
            outline,
        };
        (!revision.sizes.is_empty()).then_some(revision)
    }
}

impl Reader {
    /// A fresh entity keeps late page, search and thumbnail results from
    /// the previous revision out of the new one.
    pub fn revised(&self, mut revision: Revision, cx: &mut Context<Self>) -> Self {
        let document = revision.document;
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
        reader.width = self.width;
        reader.device = self.device;
        reader.scroll_x.set(self.scroll_x.get());
        reader.annotations = self.annotations.clone();
        reader.list.reset(sizes.len());
        reader.list.scroll_to(top);
        reader.state = State::Open {
            document,
            sizes,
            outline,
        };
        reader
    }
}
