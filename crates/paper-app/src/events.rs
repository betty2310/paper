//! Engine events reach the UI through a channel. The engine calls the
//! observer on its own threads; the workspace reads every queued event on the
//! UI thread and redraws once.

use paper_engine::{EngineObserver, LookupStatus, PdfStatus, PdfStep};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineEvent {
    Items,
    Collections,
    Tags,
    /// A paper's metadata lookup started, finished, or failed.
    Lookup(String, LookupStatus),
    /// A paper's PDF search started, found a PDF, found none, or failed.
    Pdf(String, PdfStatus),
    /// A running PDF search asks another source, or more of the file came.
    PdfStep(String, PdfStep),
}

pub struct ChannelObserver(pub async_channel::Sender<EngineEvent>);

impl ChannelObserver {
    fn send(&self, event: EngineEvent) {
        // The channel is unbounded, and a closed one means the window is gone.
        let _ = self.0.try_send(event);
    }
}

impl EngineObserver for ChannelObserver {
    fn items_changed(&self, _ids: Vec<String>) {
        self.send(EngineEvent::Items);
    }
    fn collections_changed(&self) {
        self.send(EngineEvent::Collections);
    }
    fn tags_changed(&self) {
        self.send(EngineEvent::Tags);
    }
    fn lookup_progress(&self, item_id: String, status: LookupStatus) {
        self.send(EngineEvent::Lookup(item_id, status));
    }
    fn pdf_progress(&self, item_id: String, status: PdfStatus) {
        self.send(EngineEvent::Pdf(item_id, status));
    }
    fn pdf_step(&self, item_id: String, step: PdfStep) {
        self.send(EngineEvent::PdfStep(item_id, step));
    }
    fn topics_added(&self, _item_id: String, _tags: Vec<String>) {}
}
