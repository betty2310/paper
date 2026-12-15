//! Engine events reach the UI through a channel. The engine calls the
//! observer on its own threads; the workspace reads every queued event on the
//! UI thread and redraws once.

use paper_engine::{EngineObserver, LookupStatus, PdfStatus, PdfStep};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineEvent {
    Items,
    Collections,
    Tags,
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
    fn lookup_progress(&self, _item_id: String, _status: LookupStatus) {}
    fn pdf_progress(&self, _item_id: String, _status: PdfStatus) {}
    fn pdf_step(&self, _item_id: String, _step: PdfStep) {}
    fn topics_added(&self, _item_id: String, _tags: Vec<String>) {}
}
