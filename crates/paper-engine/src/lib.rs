//! The public API of the Paper engine: one `Engine` per open library.
//!
//! The shape follows `docs/ARCHITECTURE.md`. Reads the UI needs on every
//! keystroke (`list_items`, `item_detail`, `collection_tree`) are synchronous
//! and run against the database on the caller's thread. Anything that touches
//! the network is an `async fn` whose work runs on the engine's own thread
//! pool. Events reach the app through `EngineObserver` on engine threads.
//!
//! Nothing here knows about a UI. `paper-app` and `paper-mcp` call this API.

mod export;
mod import;
mod pool;
mod reader;
mod references;
mod topics;

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub use paper_cite::{Citation, CitationStyle};
pub use paper_core::{
    Annotation, AnnotationKind, AnnotationPatch, AttachmentFile, AttachmentRow, CitationLink,
    CollectionNode, Creator, CreatorRole, Figure, FigureSource, Identification, ImportedPdf,
    ItemDetail, ItemFields, ItemKind, ItemQuery, ItemRow, LookupStatus, MAX_RECENT_LIBRARIES,
    MetadataPatch, NewAnnotation, OpenedPdf, PagePoint, PageRect, PaperError, PdfPageText,
    PdfStatus, PdfStep, PdfText, PinnedBox, Quad, RECENTLY_ADDED_DAYS, Reference, ReferencePart,
    ReferenceSource, References, Scope, Settings, SortColumn, SourceRecord, Tag, Topic,
    WindowState, WorkPreview, text_box,
};
use paper_core::{Library, SettingsStore};
pub use paper_fetch::HttpClient;
use paper_fetch::{Contact, FetchError, PdfQuery, Resolver, UreqClient};
pub use paper_ids::Identifier;

pub use crate::export::ExportedPdf;
use crate::pool::{PoolError, ThreadPool};
pub use crate::reader::ReaderTabs;
use crate::references::ReferenceJob;
pub use crate::topics::TopicTags;
use crate::topics::{JEV_SOURCE, TopicJob};

/// Threads for lookups and downloads.
const POOL_SIZE: usize = 4;
/// How many `delete_items` batches `undo_delete` remembers.
const MAX_UNDO_BATCHES: usize = 100;

type Result<T> = std::result::Result<T, PaperError>;

type SharedObserver = Arc<Mutex<Option<Arc<dyn EngineObserver>>>>;
/// Items whose PDF search is running, so one item never has two.
type PdfSearches = Arc<Mutex<HashSet<String>>>;
/// Batches of ids from `delete_items`, most recent last.
type UndoBatches = Arc<Mutex<Vec<Vec<String>>>>;
/// Files being added now, by SHA-256, with the item each became. A job
/// holds the lock while it matches a file and makes its item, so two opens
/// or drops of one file at once make one item.
type Adding = Arc<Mutex<HashMap<String, String>>>;
/// The size and modified time of each document's original file when its
/// copy was last checked, by attachment id. Held during a refresh, so two
/// refreshes never write one copy at once.
type Originals = Arc<Mutex<HashMap<String, (std::time::SystemTime, u64)>>>;
type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/// Events from the engine. An event caused by a synchronous call arrives on
/// the caller's thread before that call returns; everything a lookup does
/// after it leaves for the network arrives on an engine thread. An app must
/// therefore hop to its UI thread asynchronously (never with a blocking
/// dispatch) before touching a view.
pub trait EngineObserver: Send + Sync {
    /// These items were added, changed, deleted, or restored. Reload the rows.
    fn items_changed(&self, ids: Vec<String>);
    /// The collection tree or its item counts changed.
    fn collections_changed(&self);
    /// The tag list or its item counts changed.
    fn tags_changed(&self);
    /// A metadata lookup for an item started, finished, or failed.
    fn lookup_progress(&self, item_id: String, status: LookupStatus);
    /// The open access PDF search for an item started, found a PDF, found
    /// none, or failed. `items_changed` follows a found PDF.
    fn pdf_progress(&self, item_id: String, status: PdfStatus);
    /// A running PDF search moved on: it asks another source, or more of the
    /// file arrived. Download steps come at most every `PDF_STEP_INTERVAL`,
    /// plus the last one.
    fn pdf_step(&self, item_id: String, step: PdfStep);
    /// A paper that was just added got these tags from the topic list.
    /// `tags_changed` comes first. `tag_with_topics` returns its tags
    /// instead of sending this.
    fn topics_added(&self, item_id: String, tags: Vec<String>);
}

/// How an engine is built. Tests swap the settings directory and the HTTP
/// client; the app uses `Default`.
#[derive(Default)]
pub struct EngineOptions {
    /// Where `settings.json` lives. Default: the platform config directory.
    pub settings_dir: Option<PathBuf>,
    /// The HTTP client for lookups. Default: `ureq` with the platform roots.
    pub http: Option<Arc<dyn HttpClient>>,
    /// Do not search for a PDF after a lookup; only `find_pdf` does. Tests
    /// that count requests or events use it.
    pub manual_pdf_search: bool,
    /// Open the library for reading only, beside the app that may have it
    /// open, as the MCP server does. Nothing is written: not the library,
    /// not the recent list, and no citation keys. Every write fails.
    pub read_only: bool,
}

/// One open library.
pub struct Engine {
    library: Arc<Library>,
    settings: Arc<SettingsStore>,
    resolver: Arc<Resolver>,
    pool: Mutex<Option<ThreadPool>>,
    /// Shared with lookup jobs, so `close` and `set_observer` reach them too.
    observer: SharedObserver,
    undo: UndoBatches,
    pdf_searches: PdfSearches,
    adding: Adding,
    originals: Originals,
    manual_pdf_search: bool,
    /// Held while the library is open, so other processes can tell the app
    /// has it open. `None` for a read-only engine.
    app_lock: Mutex<Option<File>>,
    closed: AtomicBool,
}

impl Engine {
    /// Opens the library folder at `path`. Fails if it is not a library.
    pub fn open_library(path: impl AsRef<Path>) -> Result<Engine> {
        Engine::open_library_with(path, EngineOptions::default())
    }

    /// Creates a new library folder at `path` and opens it. Fails if the folder
    /// already holds a library.
    pub fn create_library(path: impl AsRef<Path>) -> Result<Engine> {
        Engine::create_library_with(path, EngineOptions::default())
    }

    pub fn open_library_with(path: impl AsRef<Path>, options: EngineOptions) -> Result<Engine> {
        let library = if options.read_only {
            Library::open_read_only(path)?
        } else {
            Library::open(path)?
        };
        Engine::start(library, options)
    }

    pub fn create_library_with(path: impl AsRef<Path>, options: EngineOptions) -> Result<Engine> {
        let library = Library::create(path)?;
        Engine::start(library, options)
    }

    fn start(library: Library, options: EngineOptions) -> Result<Engine> {
        let settings_dir = match options.settings_dir {
            Some(dir) => dir,
            None => SettingsStore::default_dir()?,
        };
        let settings = SettingsStore::open(settings_dir);
        let app_lock = if options.read_only {
            None
        } else {
            // A read-only config directory must not keep the user out of their library.
            if let Err(error) = settings.remember_library(library.dir()) {
                tracing::warn!(%error, "could not add the library to the recent list");
            }
            // Libraries from before citation keys get theirs once, here.
            match library.items_without_citation_key(LookupStatus::Done) {
                Ok(ids) => {
                    give_citation_keys(&library, &ids);
                }
                Err(error) => tracing::warn!(%error, "could not list items without citation keys"),
            }
            reader::hold_app_lock(library.dir())
        };
        let http = options.http.unwrap_or_else(|| Arc::new(UreqClient::new()));
        tracing::info!(path = %library.dir().display(), "library opened");
        Ok(Engine {
            library: Arc::new(library),
            settings: Arc::new(settings),
            resolver: Arc::new(Resolver::new(http)),
            pool: Mutex::new(Some(ThreadPool::new(POOL_SIZE))),
            observer: Arc::new(Mutex::new(None)),
            undo: Arc::new(Mutex::new(Vec::new())),
            pdf_searches: Arc::new(Mutex::new(HashSet::new())),
            adding: Arc::new(Mutex::new(HashMap::new())),
            originals: Arc::new(Mutex::new(HashMap::new())),
            manual_pdf_search: options.manual_pdf_search,
            app_lock: Mutex::new(app_lock),
            closed: AtomicBool::new(false),
        })
    }

    pub fn library_path(&self) -> &Path {
        self.library.dir()
    }

    /// Stops accepting work; every later call returns `PaperError::Closed`.
    /// Returns at once. A lookup that is still waiting on the network finishes
    /// on its own thread without telling the observer, and the database closes
    /// when the last of the engine and such lookups goes away.
    pub fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        let pool = self.pool.lock().unwrap().take();
        drop(pool);
        *self.observer.lock().unwrap() = None;
        if let Some(lock) = self.app_lock.lock().unwrap().take() {
            reader::release_app_lock(self.library.dir(), lock);
        }
        tracing::info!(path = %self.library.dir().display(), "library closed");
    }

    /// Replaces the observer. The engine keeps it alive until replaced or closed.
    pub fn set_observer(&self, observer: Arc<dyn EngineObserver>) {
        *self.observer.lock().unwrap() = Some(observer);
    }

    // ----- items -----

    /// The rows of the library table. Synchronous: this is called on every keystroke.
    pub fn list_items(&self, query: &ItemQuery) -> Result<Vec<ItemRow>> {
        self.ensure_open()?;
        self.library.list_items(query)
    }

    pub fn item_detail(&self, id: &str) -> Result<ItemDetail> {
        self.ensure_open()?;
        self.library.item(id)
    }

    /// The live item that `reference` names: its id, its citation key, or
    /// its DOI or arXiv ID in any form `add_by_identifier` takes.
    pub fn find_item(&self, reference: &str) -> Result<Option<String>> {
        self.ensure_open()?;
        let reference = reference.trim();
        match self.library.item_row(reference) {
            Ok(row) => return Ok(Some(row.id)),
            Err(PaperError::NotFound { .. }) => {}
            Err(error) => return Err(error),
        }
        if let Some(id) = self.library.find_item_by_citation_key(reference)? {
            return Ok(Some(id));
        }
        let Some(identifier) = Identifier::parse(reference) else {
            return Ok(None);
        };
        Ok(self
            .library
            .find_item_by_doi(&identifier.doi())?
            .filter(|found| !found.deleted)
            .map(|found| found.item_id))
    }

    /// Adds a paper by DOI, doi.org URL, or arXiv ID.
    ///
    /// The item appears at once with the identifier as its title and a
    /// `Pending` lookup status, so the table can show a progress line. The
    /// metadata lookup then runs on an engine thread; when it finishes the
    /// item is updated and returned. If the lookup fails the item stays with
    /// a `Failed` status for `retry_lookup`, and the error names it.
    ///
    /// If the DOI is already in the library, `PaperError::Duplicate` carries
    /// the existing item's id so the app can select it. A deleted item with
    /// the same DOI is restored and looked up again.
    pub async fn add_by_identifier(&self, text: &str) -> Result<ItemRow> {
        self.ensure_open()?;
        let identifier = Identifier::parse(text).ok_or_else(|| PaperError::InvalidIdentifier {
            text: text.trim().to_string(),
        })?;
        let doi = identifier.doi();

        let (item_id, placeholder) = match self.library.find_item_by_doi(&doi)? {
            Some(found) if !found.deleted => {
                return Err(PaperError::Duplicate {
                    doi,
                    item_id: found.item_id,
                });
            }
            Some(found) => {
                self.library
                    .restore_items(std::slice::from_ref(&found.item_id))?;
                self.library
                    .set_lookup_status(&found.item_id, LookupStatus::Pending)?;
                forget_undo(&self.undo, &found.item_id);
                (found.item_id, false)
            }
            None => {
                let placeholder = ItemFields {
                    kind: Some(if identifier.arxiv_id().is_some() {
                        ItemKind::Preprint
                    } else {
                        ItemKind::Other
                    }),
                    doi: Some(doi.clone()),
                    arxiv_id: identifier.arxiv_id(),
                    title: identifier.to_string(),
                    ..ItemFields::default()
                };
                let id = self
                    .library
                    .insert_item(&placeholder, LookupStatus::Pending)?;
                (id, true)
            }
        };
        self.notify(|observer| observer.items_changed(vec![item_id.clone()]));
        self.lookup(item_id, identifier, placeholder).await
    }

    /// Runs the metadata lookup again for an item whose lookup failed or that
    /// was added offline. Every field is replaced by what the lookup returns.
    pub async fn retry_lookup(&self, item_id: &str) -> Result<ItemRow> {
        self.ensure_open()?;
        let detail = self.library.item(item_id)?;
        let identifier = match (&detail.fields.doi, &detail.fields.arxiv_id) {
            // The arXiv ID the user typed beats its own DataCite DOI, but a
            // journal DOI the user entered beats the arXiv ID.
            (Some(doi), Some(arxiv)) if Identifier::Doi(doi.clone()).arxiv_id().is_some() => {
                Identifier::Arxiv(arxiv.clone())
            }
            (Some(doi), _) => Identifier::Doi(doi.clone()),
            (None, Some(arxiv)) => Identifier::Arxiv(arxiv.clone()),
            (None, None) => return self.identify_again(detail).await,
        };
        self.library
            .set_lookup_status(item_id, LookupStatus::Pending)?;
        self.notify(|observer| observer.items_changed(vec![item_id.to_string()]));
        self.lookup(item_id.to_string(), identifier, false).await
    }

    /// `retry_lookup` for an item without an identifier: works out again which
    /// paper its PDF is, as `import_pdf` does.
    async fn identify_again(&self, detail: ItemDetail) -> Result<ItemRow> {
        let title = detail.fields.title;
        let Some(pdf) = detail.attachments.iter().find(|a| a.mime == PDF_MIME) else {
            return Err(PaperError::InvalidIdentifier { text: title });
        };
        let path = self.library.attachment_path(pdf);
        self.library
            .set_lookup_status(&detail.id, LookupStatus::Pending)?;
        self.notify(|observer| observer.items_changed(vec![detail.id.clone()]));
        let api_key = self.anthropic_api_key();
        self.run_lookup(detail.id, title.clone(), false, move |resolver, contact| {
            let bytes = std::fs::read(&path).map_err(|error| FetchError::Network {
                message: error.to_string(),
            })?;
            import::identify_again(bytes, &title, resolver, contact, api_key.as_deref())
        })
        .await
    }

    fn anthropic_api_key(&self) -> Option<String> {
        Some(
            self.settings
                .settings()
                .anthropic_api_key
                .trim()
                .to_string(),
        )
        .filter(|key| !key.is_empty())
    }

    /// Looks up `identifier` and writes the result into the item. `placeholder`
    /// says the row was inserted for this lookup and holds nothing the user
    /// made.
    async fn lookup(
        &self,
        item_id: String,
        identifier: Identifier,
        placeholder: bool,
    ) -> Result<ItemRow> {
        self.run_lookup(
            item_id,
            identifier.doi(),
            placeholder,
            move |resolver, contact| resolver.lookup(&identifier, contact),
        )
        .await
    }

    /// Runs `lookup` and writes its result into the item, all on an engine
    /// thread: the caller only awaits the final row. Errors name the paper by
    /// `doi`, or by its title when it has none.
    async fn run_lookup(
        &self,
        item_id: String,
        doi: String,
        placeholder: bool,
        lookup: impl FnOnce(&Resolver, &Contact) -> std::result::Result<paper_fetch::Lookup, FetchError>
        + Send
        + 'static,
    ) -> Result<ItemRow> {
        let job = LookupJob {
            library: Arc::clone(&self.library),
            observer: Arc::clone(&self.observer),
            item_id,
            doi,
        };
        let fallback = job.clone();
        let resolver = Arc::clone(&self.resolver);
        let contact = Contact::new(self.settings.settings().contact_email);
        match self
            .run(move || job.run(|| lookup(&resolver, &contact), placeholder))
            .await
        {
            Ok(Ok(row)) => {
                // The PDF search runs on its own; the caller only waits for
                // the metadata. Its progress arrives through the observer.
                if !self.manual_pdf_search && !row.has_pdf {
                    match self.start_pdf_search(&row.id) {
                        Ok(PdfSearch::Running(search)) => drop(search),
                        Ok(PdfSearch::Attached(_)) => {}
                        Err(error) => tracing::info!(%error, "no PDF search after the lookup"),
                    }
                }
                self.start_topic_tags(&row.id);
                Ok(row)
            }
            Ok(outcome) => outcome,
            Err(PoolError::Closed) => Err(PaperError::Closed),
            // The job died before it could mark the row, so do that here.
            Err(PoolError::Panicked(message)) => fallback.fail(PaperError::Lookup {
                doi: fallback.doi.clone(),
                item_id: fallback.item_id.clone(),
                message: format!("the lookup crashed: {message}"),
            }),
        }
    }

    /// Adds a paper from a PDF file, such as one dropped on the window.
    ///
    /// A row named after the file appears at once with a `Pending` lookup.
    /// On an engine thread the engine then works out which paper the file is
    /// (see `Identification`), fills in the metadata, and copies the PDF into
    /// the library. The original file is left where it was.
    ///
    /// When nothing identifies the paper, the item stays with the PDF, the
    /// title found in it, and a `Failed` lookup, so the user can enter a DOI.
    /// When the paper is in the library already, its item gets the PDF if it
    /// had none, the new row goes away, and `PaperError::Duplicate` names the
    /// existing item. Fails with `NotPdf` for anything but a PDF.
    pub async fn import_pdf(&self, path: &str) -> Result<ImportedPdf> {
        self.ensure_open()?;
        let settings = self.settings.settings();
        let job = import::ImportJob {
            library: Arc::clone(&self.library),
            observer: Arc::clone(&self.observer),
            resolver: Arc::clone(&self.resolver),
            undo: Arc::clone(&self.undo),
            adding: Arc::clone(&self.adding),
            contact: Contact::new(settings.contact_email),
            api_key: self.anthropic_api_key(),
        };
        let path = std::path::absolute(path).unwrap_or_else(|_| PathBuf::from(path));
        let outcome = match self.run(move || job.run(&path)).await {
            Ok(outcome) => outcome,
            Err(PoolError::Closed) => Err(PaperError::Closed),
            Err(PoolError::Panicked(message)) => Err(PaperError::Io { message }),
        };
        if let Ok(imported) = &outcome
            && !matches!(
                imported.identification,
                Identification::NotFound | Identification::Failed { .. }
            )
        {
            self.start_topic_tags(&imported.item.id);
        }
        outcome
    }

    /// Opens a PDF from outside the library, such as one double-clicked in
    /// Finder. A document copied from the same path, or a PDF with the same
    /// bytes, opens that item, so one file never makes two. Any other file
    /// becomes a document: an item named after the PDF's title metadata or
    /// else the file name, with a copy of the file and a link to the
    /// original. Nothing is looked up, because an unpublished PDF has no DOI
    /// to find, and the original file is left where it was.
    ///
    /// Fails with `NotPdf` for anything but a PDF.
    pub async fn open_pdf(&self, path: &str) -> Result<OpenedPdf> {
        self.ensure_open()?;
        let library = Arc::clone(&self.library);
        let observer = Arc::clone(&self.observer);
        let adding = Arc::clone(&self.adding);
        let originals = Arc::clone(&self.originals);
        let path = std::path::absolute(path).unwrap_or_else(|_| PathBuf::from(path));
        let outcome = self
            .run(move || {
                let bytes = std::fs::read(&path)?;
                if !paper_fetch::is_pdf(&bytes) {
                    return Err(PaperError::NotPdf {
                        path: path.display().to_string(),
                    });
                }
                let adding = adding.lock().unwrap();
                if let Some(found) = library.find_pdf(&path, &bytes)? {
                    library.link_original(&found.attachment_id, &path)?;
                    // Only a document matches by path with other bytes: a
                    // draft compiled again since its copy was made.
                    let changed = found.same_path
                        && !found.same_bytes
                        && refresh_copy(&library, &originals, &found.attachment_id, &path)?;
                    return Ok(OpenedPdf {
                        item: library.item_row(&found.item_id)?,
                        added: false,
                        changed,
                    });
                }
                if let Some(id) = adding.get(&paper_core::sha256_hex(&bytes)) {
                    return Ok(OpenedPdf {
                        item: library.item_row(id)?,
                        added: false,
                        changed: false,
                    });
                }
                let fields = ItemFields {
                    kind: Some(ItemKind::Document),
                    title: document_title(&bytes, &path),
                    ..ItemFields::default()
                };
                let id = library.insert_item(&fields, LookupStatus::Done)?;
                let source = paper_core::file_url(&path);
                if let Err(error) = library.add_pdf(&id, &bytes, source.as_deref()) {
                    library.purge_item(&id)?;
                    return Err(error);
                }
                give_citation_keys(&library, std::slice::from_ref(&id));
                notify(&observer, |observer| {
                    observer.items_changed(vec![id.clone()])
                });
                Ok(OpenedPdf {
                    item: library.item_row(&id)?,
                    added: true,
                    changed: false,
                })
            })
            .await;
        match outcome {
            Ok(outcome) => outcome,
            Err(PoolError::Closed) => Err(PaperError::Closed),
            Err(PoolError::Panicked(message)) => Err(PaperError::Io { message }),
        }
    }

    /// Adds an item the user typed in, such as a document that has no DOI
    /// yet. Only the title is required. Nothing is looked up: the item keeps
    /// exactly these fields, and `attach_file` gives it a PDF.
    ///
    /// Fails with `Duplicate` when the DOI is in the library already.
    pub fn create_item(&self, fields: &ItemFields) -> Result<ItemRow> {
        self.ensure_open()?;
        let mut fields = fields.clone();
        fields.title = fields.title.trim().to_string();
        if fields.title.is_empty() {
            return Err(PaperError::Library {
                message: "A paper needs a title.".to_string(),
            });
        }
        fields.doi = normalized_doi(fields.doi.as_deref())?;
        fields.arxiv_id = normalized_arxiv_id(fields.arxiv_id.as_deref())?;
        let id = self.library.insert_item(&fields, LookupStatus::Done)?;
        give_citation_keys(&self.library, std::slice::from_ref(&id));
        self.notify(|observer| observer.items_changed(vec![id.clone()]));
        self.library.item_row(&id)
    }

    /// Applies the fields the user edited in the metadata editor.
    pub fn update_metadata(&self, id: &str, patch: &MetadataPatch) -> Result<()> {
        self.ensure_open()?;
        let mut patch = patch.clone();
        if let Some(doi) = patch.doi.as_deref().filter(|doi| !doi.is_empty()) {
            patch.doi = normalized_doi(Some(doi))?;
        }
        if let Some(arxiv) = patch.arxiv_id.as_deref().filter(|id| !id.is_empty()) {
            patch.arxiv_id = normalized_arxiv_id(Some(arxiv))?;
        }
        if let Some(key) = &mut patch.citation_key {
            *key = key.trim().to_string();
            if !key.is_empty() && !paper_cite::is_valid_key(key) {
                return Err(PaperError::Library {
                    message: format!(
                        "“{key}” cannot be a citation key. Use letters, digits, and - _ : . / without spaces."
                    ),
                });
            }
        }
        self.library.update_metadata(id, &patch)?;
        // A PDF Paper could not identify that the user keeps as a document
        // has nothing left to look up.
        if patch.kind == Some(ItemKind::Document) {
            self.library.set_lookup_status(id, LookupStatus::Done)?;
        }
        // An emptied key is made again from the metadata as it is now.
        if patch.citation_key.as_deref() == Some("") {
            give_citation_keys(&self.library, &[id.to_string()]);
        }
        self.notify(|observer| observer.items_changed(vec![id.to_string()]));
        Ok(())
    }

    /// Moves items to the trash. `undo_delete` brings back the last batch.
    pub fn delete_items(&self, ids: &[String]) -> Result<()> {
        self.ensure_open()?;
        let deleted = self.library.delete_items(ids)?;
        if deleted.is_empty() {
            return Ok(());
        }
        let mut undo = self.undo.lock().unwrap();
        undo.push(deleted.clone());
        if undo.len() > MAX_UNDO_BATCHES {
            undo.remove(0);
        }
        drop(undo);
        self.notify(|observer| observer.items_changed(deleted));
        self.notify(|observer| observer.collections_changed());
        self.notify(|observer| observer.tags_changed());
        Ok(())
    }

    /// Restores the most recent `delete_items` batch and returns the ids that
    /// are live again. Returns an empty list when there is nothing to undo.
    pub fn undo_delete(&self) -> Result<Vec<String>> {
        self.ensure_open()?;
        let Some(batch) = self.undo.lock().unwrap().pop() else {
            return Ok(Vec::new());
        };
        let restored = self.library.restore_items(&batch)?;
        if !restored.is_empty() {
            self.notify(|observer| observer.items_changed(restored.clone()));
            self.notify(|observer| observer.collections_changed());
            self.notify(|observer| observer.tags_changed());
        }
        Ok(restored)
    }

    /// Groups of items that hold the same PDF, oldest first in each group.
    pub fn duplicate_groups(&self) -> Result<Vec<Vec<String>>> {
        self.ensure_open()?;
        self.library.duplicate_groups()
    }

    /// Merges each group, such as one of `duplicate_groups`, into its first
    /// item, with the highlights, notes, tags, and collections of the
    /// others, and deletes the others in one batch that `undo_delete`
    /// restores. The files stay in the library. Returns how many items were
    /// merged away.
    pub fn merge_duplicates(&self, groups: &[Vec<String>]) -> Result<usize> {
        self.ensure_open()?;
        let mut merged = Vec::new();
        let mut kept = Vec::new();
        for group in groups {
            let Some((keep, others)) = group.split_first() else {
                continue;
            };
            merged.extend(self.library.merge_items(keep, others)?);
            kept.push(keep.clone());
        }
        if merged.is_empty() {
            return Ok(0);
        }
        let mut undo = self.undo.lock().unwrap();
        undo.push(merged.clone());
        if undo.len() > MAX_UNDO_BATCHES {
            undo.remove(0);
        }
        drop(undo);
        let count = merged.len();
        merged.extend(kept);
        self.notify(|observer| observer.items_changed(merged));
        self.notify(|observer| observer.collections_changed());
        self.notify(|observer| observer.tags_changed());
        Ok(count)
    }

    /// Whether `undo_delete` has something to restore.
    pub fn can_undo_delete(&self) -> bool {
        !self.undo.lock().unwrap().is_empty()
    }

    // ----- attachments -----

    /// Looks for an open access PDF (arXiv, OpenAlex, Unpaywall, Europe PMC),
    /// downloads it into the library, and attaches it. Adding a paper starts
    /// this on its own; the app calls it to search again. An item that has a
    /// PDF already returns it without touching the network.
    ///
    /// Fails with `PdfNotFound` when no source offers one, and with `Network`
    /// when the search could not finish.
    pub async fn find_pdf(&self, item_id: &str) -> Result<AttachmentRow> {
        match self.start_pdf_search(item_id)? {
            PdfSearch::Attached(row) => Ok(row),
            PdfSearch::Running(search) => search.await,
        }
    }

    /// Queues the PDF search on the pool at once, so dropping the returned
    /// future does not cancel it.
    fn start_pdf_search(&self, item_id: &str) -> Result<PdfSearch> {
        self.ensure_open()?;
        let detail = self.library.item(item_id)?;
        if let Some(pdf) = detail.attachments.iter().find(|a| a.mime == PDF_MIME) {
            return Ok(PdfSearch::Attached(pdf.clone()));
        }
        if detail.fields.doi.is_none() && detail.fields.arxiv_id.is_none() {
            return Err(PaperError::PdfNotFound {
                item_id: item_id.to_string(),
            });
        }
        if !self
            .pdf_searches
            .lock()
            .unwrap()
            .insert(item_id.to_string())
        {
            return Err(PaperError::Library {
                message: "Paper is already looking for this PDF.".to_string(),
            });
        }
        let settings = self.settings.settings();
        let job = PdfJob {
            library: Arc::clone(&self.library),
            observer: Arc::clone(&self.observer),
            searches: Arc::clone(&self.pdf_searches),
            item_id: item_id.to_string(),
        };
        let query = PdfQuery {
            doi: detail.fields.doi,
            arxiv_id: detail.fields.arxiv_id,
            openalex_api_key: Some(settings.openalex_api_key).filter(|key| !key.is_empty()),
        };
        let contact = Contact::new(settings.contact_email);
        job.report(PdfStatus::Searching);
        let fallback = job.clone();
        let resolver = Arc::clone(&self.resolver);
        let running = self.run(move || job.run(&resolver, &query, &contact));
        Ok(PdfSearch::Running(Box::pin(async move {
            match running.await {
                Ok(outcome) => outcome,
                Err(PoolError::Closed) => {
                    fallback.finish();
                    Err(PaperError::Closed)
                }
                Err(PoolError::Panicked(message)) => {
                    fallback.finish();
                    fallback.report(PdfStatus::Failed);
                    Err(PaperError::Network { message })
                }
            }
        })))
    }

    /// Copies a PDF the user chose into the library and attaches it. The
    /// original file is left where it was.
    pub async fn attach_file(&self, item_id: &str, path: &str) -> Result<AttachmentRow> {
        self.ensure_open()?;
        let library = Arc::clone(&self.library);
        let observer = Arc::clone(&self.observer);
        let item_id = item_id.to_string();
        let path = std::path::absolute(path).unwrap_or_else(|_| PathBuf::from(path));
        let outcome = self
            .run(move || {
                let bytes = std::fs::read(&path)?;
                if !paper_fetch::is_pdf(&bytes) {
                    return Err(PaperError::NotPdf {
                        path: path.display().to_string(),
                    });
                }
                let source = paper_core::file_url(&path);
                let row = library.add_pdf(&item_id, &bytes, source.as_deref())?;
                notify(&observer, |observer| {
                    observer.items_changed(vec![item_id.clone()])
                });
                Ok(row)
            })
            .await;
        match outcome {
            Ok(outcome) => outcome,
            Err(PoolError::Closed) => Err(PaperError::Closed),
            Err(PoolError::Panicked(message)) => Err(PaperError::Io { message }),
        }
    }

    /// Copies a document's original file into the library again when it
    /// changed since the last check, as a draft does each time it is
    /// compiled. See `refresh_documents`. Returns true when the copy changed.
    pub async fn refresh_document(&self, attachment_id: &str) -> Result<bool> {
        let only = Some(attachment_id.to_string());
        Ok(!self.refresh_copies(only).await?.is_empty())
    }

    /// Keeps the library's copy of each document in step with the file it
    /// was copied from. A check costs one look at the file's size and
    /// modified time; only a file that changed is read. A copy changes only
    /// to a complete PDF, and keeps its highlights and notes. A missing
    /// original leaves the copy as it is, and the original is never
    /// written. Papers keep their copy: a path such as Downloads/paper.pdf
    /// may hold another paper later. Returns the ids of the attachments whose
    /// copy changed.
    pub async fn refresh_documents(&self) -> Result<Vec<String>> {
        self.refresh_copies(None).await
    }

    async fn refresh_copies(&self, only: Option<String>) -> Result<Vec<String>> {
        self.ensure_open()?;
        let library = Arc::clone(&self.library);
        let observer = Arc::clone(&self.observer);
        let originals = Arc::clone(&self.originals);
        let outcome = self
            .run(move || {
                let mut changed = Vec::new();
                let mut items = Vec::new();
                for pdf in library.document_pdfs()? {
                    if only.as_ref().is_some_and(|only| *only != pdf.id) {
                        continue;
                    }
                    let Some(original) = &pdf.original_path else {
                        continue;
                    };
                    match refresh_copy(&library, &originals, &pdf.id, Path::new(original)) {
                        Ok(true) => {
                            items.push(pdf.item_id.clone());
                            changed.push(pdf.id);
                        }
                        Ok(false) => {}
                        Err(error) if only.is_some() => return Err(error),
                        Err(error) => {
                            tracing::warn!(%error, original, "could not refresh a document's copy")
                        }
                    }
                }
                if !items.is_empty() {
                    notify(&observer, |observer| observer.items_changed(items));
                }
                Ok(changed)
            })
            .await;
        match outcome {
            Ok(outcome) => outcome,
            Err(PoolError::Closed) => Err(PaperError::Closed),
            Err(PoolError::Panicked(message)) => Err(PaperError::Io { message }),
        }
    }

    /// Counts the pages of each PDF that has no count yet, so the app can
    /// say how long a paper is and how far the user read. A PDF that cannot
    /// be read counts 0 pages and is not read again; a file that is missing
    /// now is tried again next time. Reading a PDF takes a moment, so the
    /// observer hears of the items a few at a time. Returns how many PDFs
    /// got a count.
    pub async fn count_pages(&self) -> Result<usize> {
        /// PDFs counted between two calls of the observer.
        const BATCH: usize = 16;
        self.ensure_open()?;
        let library = Arc::clone(&self.library);
        let observer = Arc::clone(&self.observer);
        let outcome = self
            .run(move || {
                let pdfs = library.uncounted_pdfs()?;
                let mut counted = 0;
                for batch in pdfs.chunks(BATCH) {
                    let mut items = Vec::new();
                    for pdf in batch {
                        let Ok(bytes) = std::fs::read(library.attachment_path(pdf)) else {
                            continue;
                        };
                        let pages = paper_identify::PdfFile::open(bytes)
                            .map_or(0, |file| file.page_count());
                        library.set_page_count(&pdf.id, pages as i32)?;
                        items.push(pdf.item_id.clone());
                    }
                    counted += items.len();
                    if !items.is_empty() {
                        notify(&observer, |observer| observer.items_changed(items));
                    }
                }
                Ok(counted)
            })
            .await;
        match outcome {
            Ok(outcome) => outcome,
            Err(PoolError::Closed) => Err(PaperError::Closed),
            Err(PoolError::Panicked(message)) => Err(PaperError::Io { message }),
        }
    }

    /// Where an attachment's file is and where the reader left it.
    pub fn attachment_file(&self, id: &str) -> Result<AttachmentFile> {
        self.ensure_open()?;
        let row = self.library.attachment(id)?;
        Ok(AttachmentFile {
            path: self.library.attachment_path(&row).display().to_string(),
            id: row.id,
            item_id: row.item_id,
            last_page: row.last_page,
            last_zoom: row.last_zoom,
        })
    }

    /// Where the first figure of a PDF attachment is: the region above its
    /// "Figure 1" caption in the first pages, or else its largest embedded
    /// image. `None` when the PDF has neither. Reading the file takes a
    /// second or two for a large PDF, so the app caches what it draws from
    /// the answer.
    pub async fn first_figure(&self, attachment_id: &str) -> Result<Option<Figure>> {
        self.ensure_open()?;
        let row = self.library.attachment(attachment_id)?;
        let path = self.library.attachment_path(&row);
        let outcome = self
            .run(move || {
                let bytes = std::fs::read(&path)?;
                let Ok(file) = paper_identify::PdfFile::open(bytes) else {
                    return Ok(None);
                };
                Ok(file.first_figure().map(|region| Figure {
                    page_index: region.page_index as i32,
                    rect: PageRect {
                        x0: region.rect.x0.into(),
                        y0: region.rect.y0.into(),
                        x1: region.rect.x1.into(),
                        y1: region.rect.y1.into(),
                    },
                    source: match region.source {
                        paper_identify::FigureSource::Caption => FigureSource::Caption,
                        paper_identify::FigureSource::LargestImage => FigureSource::LargestImage,
                    },
                }))
            })
            .await;
        match outcome {
            Ok(outcome) => outcome,
            Err(PoolError::Closed) => Err(PaperError::Closed),
            Err(PoolError::Panicked(message)) => Err(PaperError::Io { message }),
        }
    }

    /// The reference list of a PDF attachment and the in-text citations
    /// that link to it, with each entry's identifier as far as the stored
    /// records and the entry itself tell. No request. `None` when the file
    /// has no references section. Reading the file takes up to a second, so
    /// the reader asks once per open tab.
    /// A live draft uses the same immutable bytes as the reader.
    pub async fn references(
        &self,
        attachment_id: &str,
        snapshot: Option<Arc<[u8]>>,
    ) -> Result<Option<References>> {
        self.ensure_open()?;
        let job = self.reference_job(snapshot);
        let attachment_id = attachment_id.to_string();
        self.run_reference_job(move || job.read(&attachment_id))
            .await
    }

    /// `references`, after reading the works OpenAlex lists as cited by the
    /// paper, once per paper: one free request per cited work, so a few
    /// seconds the first time. Offline, it answers what `references` does.
    pub async fn resolve_references(&self, attachment_id: &str) -> Result<Option<References>> {
        self.ensure_open()?;
        let job = self.reference_job(None);
        let attachment_id = attachment_id.to_string();
        self.run_reference_job(move || {
            if let Err(error) = job.fetch_cited_works(&attachment_id) {
                tracing::warn!(%error, %attachment_id, "could not read the cited works");
            }
            job.read(&attachment_id)
        })
        .await
    }

    /// Searches Crossref for one entry that has no identifier yet, such as
    /// when the user points at it, and keeps the answer, so the next
    /// `references` has it. Returns the entry as it is now; `found_by` stays
    /// `Unresolved` when the search found nothing that fits.
    pub async fn search_reference(
        &self,
        attachment_id: &str,
        index: u32,
        snapshot: Option<Arc<[u8]>>,
    ) -> Result<Reference> {
        self.ensure_open()?;
        let job = self.reference_job(snapshot);
        let attachment_id = attachment_id.to_string();
        self.run_reference_job(move || job.search(&attachment_id, index))
            .await
    }

    /// A preview of the work a DOI, doi.org URL, or arXiv ID names: title,
    /// authors, venue, year, abstract, and the works OpenAlex relates to
    /// it, for the reader's card on a printed DOI or a cited work. One free
    /// OpenAlex read, or the metadata lookup when OpenAlex does not know
    /// it. Nothing is stored. `item_id` names the live library item with
    /// this DOI. Fails with `NotFound` when no source knows the work.
    pub async fn preview_work(&self, text: &str) -> Result<WorkPreview> {
        self.ensure_open()?;
        let identifier = Identifier::parse(text).ok_or_else(|| PaperError::InvalidIdentifier {
            text: text.trim().to_string(),
        })?;
        let (resolver, library) = (Arc::clone(&self.resolver), Arc::clone(&self.library));
        let settings = self.settings.settings();
        let key = Some(settings.openalex_api_key).filter(|key| !key.is_empty());
        let contact = Contact::new(settings.contact_email);
        self.run_reference_job(move || {
            let preview = match resolver.work_preview(&identifier, key.as_deref(), &contact) {
                Ok(preview) => preview,
                Err(FetchError::NotFound { doi }) => return Err(PaperError::NotFound { id: doi }),
                Err(error) => {
                    return Err(PaperError::Network {
                        message: error.to_string(),
                    });
                }
            };
            mark_library_items(&library, vec![preview]).map(|mut found| found.remove(0))
        })
        .await
    }

    /// The previews of works by OpenAlex id, such as a preview's `related`,
    /// in one free request, with the same `item_id` as `preview_work`.
    pub async fn related_works(&self, openalex_ids: &[String]) -> Result<Vec<WorkPreview>> {
        self.ensure_open()?;
        let (resolver, library) = (Arc::clone(&self.resolver), Arc::clone(&self.library));
        let settings = self.settings.settings();
        let key = Some(settings.openalex_api_key).filter(|key| !key.is_empty());
        let contact = Contact::new(settings.contact_email);
        let ids = openalex_ids.to_vec();
        self.run_reference_job(move || {
            let works = resolver
                .openalex_works(&ids, key.as_deref(), &contact)
                .map_err(|error| PaperError::Network {
                    message: error.to_string(),
                })?;
            mark_library_items(&library, works)
        })
        .await
    }

    fn reference_job(&self, snapshot: Option<Arc<[u8]>>) -> ReferenceJob {
        let settings = self.settings.settings();
        ReferenceJob {
            snapshot,
            library: Arc::clone(&self.library),
            resolver: Arc::clone(&self.resolver),
            contact: Contact::new(settings.contact_email),
            openalex_api_key: Some(settings.openalex_api_key).filter(|key| !key.is_empty()),
        }
    }

    async fn run_reference_job<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> Result<T> {
        match self.run(work).await {
            Ok(outcome) => outcome,
            Err(PoolError::Closed) => Err(PaperError::Closed),
            Err(PoolError::Panicked(message)) => Err(PaperError::Io { message }),
        }
    }

    /// The text of an attachment's PDF from `first_page` (0 based) on, page
    /// by page, up to the page that would take it past `max_chars`
    /// characters, and always at least one page. Reading the file takes a
    /// moment, so it runs on an engine thread.
    pub async fn pdf_text(
        &self,
        attachment_id: &str,
        first_page: u32,
        max_chars: u32,
    ) -> Result<PdfText> {
        self.ensure_open()?;
        let row = self.library.attachment(attachment_id)?;
        let path = self.library.attachment_path(&row);
        let outcome = self
            .run(move || {
                let bytes = std::fs::read(&path)?;
                let file =
                    paper_identify::PdfFile::open(bytes).map_err(|_| PaperError::NotPdf {
                        path: path.display().to_string(),
                    })?;
                let page_count = file.page_count() as u32;
                let mut pages = Vec::new();
                let mut chars = 0;
                for page_index in first_page..page_count {
                    let text = file.page_text(page_index as usize);
                    chars += text.chars().count();
                    if chars > max_chars as usize && !pages.is_empty() {
                        break;
                    }
                    pages.push(PdfPageText { page_index, text });
                }
                Ok(PdfText { page_count, pages })
            })
            .await;
        match outcome {
            Ok(outcome) => outcome,
            Err(PoolError::Closed) => Err(PaperError::Closed),
            Err(PoolError::Panicked(message)) => Err(PaperError::Io { message }),
        }
    }

    /// Tells programs beside the app, such as the MCP server, which PDFs the
    /// reader tabs show. The app calls it whenever its tabs or the tab in
    /// front change. Closing the engine forgets them.
    pub fn set_reader_tabs(&self, tabs: ReaderTabs) -> Result<()> {
        self.ensure_open()?;
        Ok(reader::write_tabs(self.library.dir(), &tabs)?)
    }

    /// The reader tabs of the app that has this library open, as it last
    /// told them with `set_reader_tabs`, or `None` when no app has the
    /// library open.
    pub fn reader_tabs(&self) -> Result<Option<ReaderTabs>> {
        self.ensure_open()?;
        Ok(reader::read_tabs(self.library.dir()))
    }

    /// Remembers the reader's page (0 based) and zoom for an attachment. The
    /// first call takes the item out of the Unread list, so only that one
    /// tells the observer.
    pub fn set_reading_position(&self, id: &str, page: i32, zoom: f64) -> Result<()> {
        self.ensure_open()?;
        let before = self.library.attachment(id)?;
        self.library.set_reading_position(id, page, zoom)?;
        if before.last_page.is_none() {
            self.notify(|observer| observer.items_changed(vec![before.item_id.clone()]));
        }
        Ok(())
    }

    // ----- annotations -----

    /// The highlights, notes, and text boxes of an attachment in reading order.
    /// Synchronous: the reader calls it once when a PDF opens.
    pub fn annotations(&self, attachment_id: &str) -> Result<Vec<Annotation>> {
        self.ensure_open()?;
        self.library.annotations(attachment_id)
    }

    /// Stores a highlight, note, or text box. Its text joins the item's search index, so
    /// the observer hears that the item changed.
    pub fn create_annotation(&self, new: &NewAnnotation) -> Result<Annotation> {
        self.ensure_open()?;
        let annotation = self.library.create_annotation(new)?;
        self.annotations_changed(&annotation.attachment_id);
        Ok(annotation)
    }

    pub fn update_annotation(&self, id: &str, patch: &AnnotationPatch) -> Result<Annotation> {
        self.ensure_open()?;
        let annotation = self.library.update_annotation(id, patch)?;
        self.annotations_changed(&annotation.attachment_id);
        Ok(annotation)
    }

    pub fn delete_annotation(&self, id: &str) -> Result<()> {
        self.ensure_open()?;
        let annotation = self.library.annotation(id)?;
        self.library.delete_annotation(id)?;
        self.annotations_changed(&annotation.attachment_id);
        Ok(())
    }

    /// Writes a copy of an attachment's PDF with its annotations in it to
    /// `path`, replacing the file there. Other apps show them as their
    /// own annotations. The library's PDF only gets read, and `path` cannot
    /// be a file in the library, or the file the PDF was copied from.
    pub async fn export_pdf(&self, attachment_id: &str, path: &str) -> Result<ExportedPdf> {
        self.ensure_open()?;
        let row = self.library.attachment(attachment_id)?;
        let annotations = self.library.annotations(attachment_id)?;
        let source = self.library.attachment_path(&row);
        let files = self.library.files_dir();
        let target = PathBuf::from(path);
        let outcome = self
            .run(move || -> Result<ExportedPdf> {
                let folder = target.parent().unwrap_or(Path::new("")).canonicalize()?;
                let name = target.file_name().unwrap_or_default().to_string_lossy();
                let file = target
                    .canonicalize()
                    .unwrap_or_else(|_| folder.join(&*name));
                let original = row
                    .original_path
                    .and_then(|original| Path::new(&original).canonicalize().ok());
                if file.starts_with(files.canonicalize()?) || original.as_ref() == Some(&file) {
                    return Err(PaperError::Io {
                        message: "this is the paper\u{2019}s own PDF. Choose another name or \
                                  folder for the copy."
                            .to_string(),
                    });
                }
                let (bytes, exported) = export::annotated(std::fs::read(&source)?, &annotations)
                    .map_err(|error| PaperError::Io {
                        message: format!("cannot add the annotations to this PDF: {error}"),
                    })?;
                let partial = folder.join(format!(".{name}.part"));
                std::fs::write(&partial, bytes)?;
                std::fs::rename(&partial, folder.join(&*name))?;
                Ok(exported)
            })
            .await;
        match outcome {
            Ok(outcome) => outcome,
            Err(PoolError::Closed) => Err(PaperError::Closed),
            Err(PoolError::Panicked(message)) => Err(PaperError::Io { message }),
        }
    }

    fn annotations_changed(&self, attachment_id: &str) {
        if let Ok(attachment) = self.library.attachment(attachment_id) {
            self.notify(|observer| observer.items_changed(vec![attachment.item_id]));
        }
    }

    // ----- collections -----

    /// All collections in depth first order with their depth and item counts.
    pub fn collection_tree(&self) -> Result<Vec<CollectionNode>> {
        self.ensure_open()?;
        self.library.collection_tree()
    }

    /// Creates a collection and returns its id.
    pub fn create_collection(&self, name: &str, parent_id: Option<&str>) -> Result<String> {
        self.ensure_open()?;
        let id = self.library.create_collection(name, parent_id)?;
        self.notify(|observer| observer.collections_changed());
        Ok(id)
    }

    pub fn rename_collection(&self, id: &str, name: &str) -> Result<()> {
        self.ensure_open()?;
        self.library.rename_collection(id, name)?;
        self.notify(|observer| observer.collections_changed());
        Ok(())
    }

    /// Moves a collection under `parent_id` (or to the top level) at `position`.
    pub fn move_collection(&self, id: &str, parent_id: Option<&str>, position: i64) -> Result<()> {
        self.ensure_open()?;
        self.library.move_collection(id, parent_id, position)?;
        self.notify(|observer| observer.collections_changed());
        Ok(())
    }

    /// Deletes a collection and its subcollections. Items stay in the library.
    pub fn delete_collection(&self, id: &str) -> Result<()> {
        self.ensure_open()?;
        self.library.delete_collection(id)?;
        self.notify(|observer| observer.collections_changed());
        Ok(())
    }

    pub fn add_to_collection(&self, collection_id: &str, item_ids: &[String]) -> Result<()> {
        self.ensure_open()?;
        self.library.add_to_collection(collection_id, item_ids)?;
        self.notify(|observer| observer.collections_changed());
        self.notify(|observer| observer.items_changed(item_ids.to_vec()));
        Ok(())
    }

    pub fn remove_from_collection(&self, collection_id: &str, item_ids: &[String]) -> Result<()> {
        self.ensure_open()?;
        self.library
            .remove_from_collection(collection_id, item_ids)?;
        self.notify(|observer| observer.collections_changed());
        self.notify(|observer| observer.items_changed(item_ids.to_vec()));
        Ok(())
    }

    // ----- tags -----

    pub fn tags(&self) -> Result<Vec<Tag>> {
        self.ensure_open()?;
        self.library.tags()
    }

    /// Replaces an item's tags. New names create tags; tags left without
    /// items disappear.
    pub fn set_tags(&self, item_id: &str, names: &[String]) -> Result<()> {
        self.ensure_open()?;
        self.library.set_tags(item_id, names)?;
        self.notify(|observer| observer.tags_changed());
        self.notify(|observer| observer.items_changed(vec![item_id.to_string()]));
        Ok(())
    }

    /// Marks papers as favorites, which every list shows first, or clears
    /// the mark.
    pub fn set_favorite(&self, item_ids: &[String], favorite: bool) -> Result<()> {
        self.ensure_open()?;
        let changed = self.library.set_favorite(item_ids, favorite)?;
        if !changed.is_empty() {
            self.notify(|observer| observer.items_changed(changed));
        }
        Ok(())
    }

    /// Marks papers as read or unread, as the Unread list counts them: read
    /// once their PDF was opened. Unread forgets where the reader left the
    /// PDF. A paper without a PDF stays unread.
    pub fn set_read(&self, item_ids: &[String], read: bool) -> Result<()> {
        self.ensure_open()?;
        let changed = self.library.set_read(item_ids, read)?;
        if !changed.is_empty() {
            self.notify(|observer| observer.items_changed(changed));
        }
        Ok(())
    }

    pub fn set_tag_color(&self, tag_id: &str, color: Option<&str>) -> Result<()> {
        self.ensure_open()?;
        self.library.set_tag_color(tag_id, color)?;
        self.notify(|observer| observer.tags_changed());
        Ok(())
    }

    /// Renames a tag. A name another tag has merges the two into that tag.
    pub fn rename_tag(&self, tag_id: &str, name: &str) -> Result<()> {
        self.ensure_open()?;
        let items = self.library.rename_tag(tag_id, name)?;
        self.notify(|observer| observer.tags_changed());
        self.notify(|observer| observer.items_changed(items));
        Ok(())
    }

    /// Takes a tag off every paper and removes it. The papers stay.
    pub fn delete_tag(&self, tag_id: &str) -> Result<()> {
        self.ensure_open()?;
        let items = self.library.delete_tag(tag_id)?;
        self.notify(|observer| observer.tags_changed());
        self.notify(|observer| observer.items_changed(items));
        Ok(())
    }

    // ----- topics -----

    /// The library's topic list, which automatic tags come from.
    pub fn topics(&self) -> Result<Vec<Topic>> {
        self.ensure_open()?;
        self.library.topics()
    }

    /// Replaces the topic list. Tags already given stay on their papers.
    pub fn set_topics(&self, topics: &[Topic]) -> Result<()> {
        self.ensure_open()?;
        self.library.set_topics(topics)
    }

    /// Asks Jev again which topics each paper is about and adds the ones it
    /// lacks as tags, even to papers tagged before. Returns the papers that
    /// got tags. Fails with `Settings` when no Jev API key is set or TypeSafe
    /// refuses it, and with the first error when no paper could be asked.
    pub async fn tag_with_topics(&self, item_ids: &[String]) -> Result<Vec<TopicTags>> {
        self.ensure_open()?;
        let Some(job) = self.topic_job() else {
            return Err(PaperError::Settings {
                message: "Add a Jev API key in Settings to tag papers with topics.".to_string(),
            });
        };
        // Queued together, so the pool's threads ask about several papers at once.
        let runs: Vec<_> = item_ids
            .iter()
            .map(|id| {
                let job = job.clone();
                let id = id.clone();
                self.run(move || job.run(&id).map(|tags| TopicTags { item_id: id, tags }))
            })
            .collect();
        let mut tagged = Vec::new();
        let mut asked = 0;
        let mut first_error = None;
        for run in runs {
            match run.await {
                Ok(Ok(result)) => {
                    asked += 1;
                    if !result.tags.is_empty() {
                        tagged.push(result);
                    }
                }
                Ok(Err(error @ PaperError::Settings { .. })) => return Err(error),
                Ok(Err(error)) => {
                    tracing::warn!(%error, "could not tag a paper with topics");
                    first_error.get_or_insert(error);
                }
                Err(PoolError::Closed) => return Err(PaperError::Closed),
                Err(PoolError::Panicked(message)) => {
                    first_error.get_or_insert(PaperError::Network { message });
                }
            }
        }
        match first_error {
            Some(error) if asked == 0 => Err(error),
            _ => Ok(tagged),
        }
    }

    /// Tags a paper that was just added, once: a paper Jev was asked about
    /// before keeps the tags the user left it. Runs on its own and reports
    /// through `topics_added`.
    fn start_topic_tags(&self, item_id: &str) {
        let Some(job) = self.topic_job() else { return };
        match self.library.has_source_record(item_id, JEV_SOURCE) {
            Ok(false) => {}
            Ok(true) => return,
            Err(error) => {
                tracing::warn!(%error, "could not check for earlier topics");
                return;
            }
        }
        let item_id = item_id.to_string();
        drop(self.run(move || match job.run(&item_id) {
            Ok(tags) if !tags.is_empty() => {
                notify(&job.observer, |o| o.topics_added(item_id.clone(), tags));
            }
            Ok(_) => {}
            Err(error) => tracing::warn!(%error, %item_id, "could not tag the paper with topics"),
        }));
    }

    /// The tagging job, or `None` without a Jev API key.
    fn topic_job(&self) -> Option<TopicJob> {
        let settings = self.settings.settings();
        let jev_api_key = settings.jev_api_key.trim().to_string();
        if jev_api_key.is_empty() {
            return None;
        }
        Some(TopicJob {
            library: Arc::clone(&self.library),
            observer: Arc::clone(&self.observer),
            resolver: Arc::clone(&self.resolver),
            contact: Contact::new(settings.contact_email),
            openalex_api_key: Some(settings.openalex_api_key).filter(|key| !key.is_empty()),
            jev_api_key,
        })
    }

    // ----- notes -----

    pub fn note(&self, item_id: &str) -> Result<Option<String>> {
        self.ensure_open()?;
        self.library.note(item_id)
    }

    /// Saves the item's Markdown note. The app debounces autosave.
    pub fn save_note(&self, item_id: &str, markdown: &str) -> Result<()> {
        self.ensure_open()?;
        self.library.save_note(item_id, markdown)?;
        self.notify(|observer| observer.items_changed(vec![item_id.to_string()]));
        Ok(())
    }

    // ----- citations -----

    /// BibTeX entries for the items, sorted by citation key, ready for the
    /// clipboard or a `.bib` file. An item without a key gets its key now and
    /// keeps it; one whose lookup is still running is cited under the key it
    /// would get, without storing it.
    pub fn bibtex(&self, ids: &[String]) -> Result<String> {
        self.ensure_open()?;
        Ok(bibtex_of(&self.cited_items(ids)?))
    }

    /// The items' reference list entries in `style`, in the style's order,
    /// as plain text and as HTML. The style's processor runs on an engine
    /// thread: loading a style takes a moment the first time.
    pub async fn citation(&self, ids: &[String], style: CitationStyle) -> Result<Citation> {
        self.ensure_open()?;
        let items = self.cited_items(ids)?;
        let outcome = self
            .run(move || {
                let cited: Vec<paper_cite::CiteItem<'_>> = items
                    .iter()
                    .map(|(key, fields)| paper_cite::CiteItem { key, fields })
                    .collect();
                paper_cite::citation(&cited, style)
            })
            .await;
        match outcome {
            Ok(citation) => Ok(citation),
            Err(PoolError::Closed) => Err(PaperError::Closed),
            Err(PoolError::Panicked(message)) => Err(PaperError::Library { message }),
        }
    }

    /// Writes `bibtex(ids)` to a `.bib` file at `path`, replacing it, and
    /// returns how many entries it holds.
    pub async fn export_bib(&self, ids: &[String], path: &str) -> Result<u32> {
        self.ensure_open()?;
        let items = self.cited_items(ids)?;
        let bibtex = bibtex_of(&items);
        let count = items.len() as u32;
        let path = PathBuf::from(path);
        let outcome = self
            .run(move || -> Result<u32> {
                std::fs::write(&path, bibtex)?;
                Ok(count)
            })
            .await;
        match outcome {
            Ok(outcome) => outcome,
            Err(PoolError::Closed) => Err(PaperError::Closed),
            Err(PoolError::Panicked(message)) => Err(PaperError::Io { message }),
        }
    }

    /// Each item's key and fields, sorted by key, giving keys to items that
    /// have finished their lookup and have none yet.
    fn cited_items(&self, ids: &[String]) -> Result<Vec<(String, ItemFields)>> {
        let mut unique = HashSet::new();
        let ids: Vec<String> = ids
            .iter()
            .filter(|id| unique.insert(id.as_str()))
            .cloned()
            .collect();
        let mut waiting = Vec::new();
        for id in &ids {
            if self.library.item(id)?.lookup_status != LookupStatus::Pending {
                waiting.push(id.clone());
            }
        }
        let given = give_citation_keys(&self.library, &waiting);
        if !given.is_empty() {
            self.notify(|observer| observer.items_changed(given));
        }
        let mut items = Vec::with_capacity(ids.len());
        for id in &ids {
            let detail = self.library.item(id)?;
            let key = detail
                .citation_key
                .unwrap_or_else(|| paper_cite::key_base(&detail.fields));
            items.push((key, detail.fields));
        }
        items.sort_by_key(|(key, _)| key.to_lowercase());
        Ok(items)
    }

    // ----- settings -----

    pub fn settings(&self) -> Settings {
        self.settings.settings()
    }

    pub fn update_settings(&self, settings: Settings) -> Result<()> {
        self.settings.update_settings(settings)
    }

    /// Libraries opened on this machine, most recent first.
    pub fn recent_libraries(&self) -> Vec<String> {
        self.settings.recent_libraries()
    }

    /// The item ids of this library's pinned reader tabs, in tab order. They
    /// are machine settings like the window layout, kept per library.
    pub fn pinned_tabs(&self) -> Vec<String> {
        self.settings.pinned_tabs(self.library.dir())
    }

    pub fn set_pinned_tabs(&self, item_ids: Vec<String>) -> Result<()> {
        self.settings.set_pinned_tabs(self.library.dir(), item_ids)
    }

    /// The boxes pinned over an attachment's PDF, the front one last. They
    /// are machine settings like the window layout: the library and the PDF
    /// do not change.
    pub fn pinned_boxes(&self, attachment_id: &str) -> Vec<PinnedBox> {
        self.settings.pinned_boxes(attachment_id)
    }

    pub fn set_pinned_boxes(&self, attachment_id: &str, boxes: Vec<PinnedBox>) -> Result<()> {
        self.settings.set_pinned_boxes(attachment_id, boxes)
    }

    // ----- internals -----

    fn ensure_open(&self) -> Result<()> {
        if self.closed.load(Ordering::SeqCst) {
            return Err(PaperError::Closed);
        }
        Ok(())
    }

    fn run<T: Send + 'static, F: FnOnce() -> T + Send + 'static>(
        &self,
        job: F,
    ) -> impl Future<Output = std::result::Result<T, PoolError>> + Send + use<T, F> {
        let pool = self.pool.lock().unwrap();
        let future = pool.as_ref().map(|pool| pool.run(job));
        async move {
            match future {
                Some(future) => future.await,
                None => Err(PoolError::Closed),
            }
        }
    }

    fn notify(&self, call: impl FnOnce(&dyn EngineObserver)) {
        notify(&self.observer, call);
    }
}

/// Gives each preview the live library item with its DOI.
fn mark_library_items(library: &Library, mut works: Vec<WorkPreview>) -> Result<Vec<WorkPreview>> {
    for work in &mut works {
        if let Some(doi) = &work.doi {
            work.item_id = library
                .find_item_by_doi(doi)?
                .filter(|found| !found.deleted)
                .map(|found| found.item_id);
        }
    }
    Ok(works)
}

/// The canonical form of a DOI the user typed; `None` for nothing typed.
fn normalized_doi(text: Option<&str>) -> Result<Option<String>> {
    match text.map(str::trim).filter(|text| !text.is_empty()) {
        None => Ok(None),
        Some(text) => {
            paper_ids::normalize_doi(text)
                .map(Some)
                .ok_or_else(|| PaperError::InvalidIdentifier {
                    text: text.to_string(),
                })
        }
    }
}

/// The canonical form of an arXiv ID the user typed; `None` for nothing typed.
fn normalized_arxiv_id(text: Option<&str>) -> Result<Option<String>> {
    match text.map(str::trim).filter(|text| !text.is_empty()) {
        None => Ok(None),
        Some(text) => paper_ids::normalize_arxiv_id(text)
            .map(Some)
            .ok_or_else(|| PaperError::InvalidIdentifier {
                text: text.to_string(),
            }),
    }
}

/// Drops an item that is live again from the `undo_delete` batches.
fn forget_undo(undo: &UndoBatches, item_id: &str) {
    let mut undo = undo.lock().unwrap();
    for batch in undo.iter_mut() {
        batch.retain(|id| id != item_id);
    }
    undo.retain(|batch| !batch.is_empty());
}

fn bibtex_of(items: &[(String, ItemFields)]) -> String {
    let cited: Vec<paper_cite::CiteItem<'_>> = items
        .iter()
        .map(|(key, fields)| paper_cite::CiteItem { key, fields })
        .collect();
    paper_cite::bibtex(&cited)
}

/// Gives each of these items that has no citation key one made from its
/// metadata, and returns the ids that got one. Keys are a convenience next to
/// the work that triggers them, so a failure is logged, not returned.
fn give_citation_keys(library: &Library, ids: &[String]) -> Vec<String> {
    let mut bases = Vec::new();
    for id in ids {
        match library.item(id) {
            Ok(detail) if detail.citation_key.is_none() => {
                bases.push((id.clone(), paper_cite::key_base(&detail.fields)));
            }
            // Deleted items get theirs when they are back and cited.
            Ok(_) | Err(PaperError::NotFound { .. }) => {}
            Err(error) => {
                tracing::warn!(%error, item_id = %id, "could not read an item for its citation key")
            }
        }
    }
    if let Err(error) = library.assign_citation_keys(&bases) {
        tracing::warn!(%error, "could not give citation keys");
        return Vec::new();
    }
    bases.into_iter().map(|(id, _)| id).collect()
}

fn notify(observer: &SharedObserver, call: impl FnOnce(&dyn EngineObserver)) {
    // Clone the observer out so the lock is not held during the callback.
    let observer = observer.lock().unwrap().clone();
    if let Some(observer) = observer {
        call(observer.as_ref());
    }
}

/// The part of a lookup that runs on an engine thread: the network call, the
/// database writes, and the events. Nothing here runs on the caller's thread.
#[derive(Clone)]
struct LookupJob {
    library: Arc<Library>,
    observer: SharedObserver,
    item_id: String,
    doi: String,
}

impl LookupJob {
    /// Says the lookup started, then runs `lookup` and writes its result.
    fn run(
        &self,
        lookup: impl FnOnce() -> std::result::Result<paper_fetch::Lookup, FetchError>,
        placeholder: bool,
    ) -> Result<ItemRow> {
        notify(&self.observer, |observer| {
            observer.lookup_progress(self.item_id.clone(), LookupStatus::Pending)
        });
        let outcome = match lookup() {
            Ok(lookup) => self
                .library
                .replace_metadata(&self.item_id, &lookup.fields, LookupStatus::Done)
                .and_then(|()| {
                    for record in &lookup.records {
                        self.library.put_source_record(
                            &self.item_id,
                            &record.source,
                            &record.json,
                        )?;
                    }
                    Ok(())
                }),
            Err(FetchError::NotFound { doi }) => Err(PaperError::MetadataNotFound {
                doi,
                item_id: self.item_id.clone(),
            }),
            Err(error) => Err(PaperError::Lookup {
                doi: self.doi.clone(),
                item_id: self.item_id.clone(),
                message: error.to_string(),
            }),
        };
        match outcome {
            Ok(()) => {
                give_citation_keys(&self.library, std::slice::from_ref(&self.item_id));
                notify(&self.observer, |observer| {
                    observer.lookup_progress(self.item_id.clone(), LookupStatus::Done)
                });
                notify(&self.observer, |observer| {
                    observer.items_changed(vec![self.item_id.clone()])
                });
                self.library.item_row(&self.item_id)
            }
            // The source answered with a DOI that another item already has
            // (an alias of the typed one). A placeholder for it is junk.
            Err(error @ PaperError::Duplicate { .. }) if placeholder => {
                tracing::warn!(doi = %self.doi, %error, "lookup found an existing item");
                self.library.purge_item(&self.item_id)?;
                notify(&self.observer, |observer| {
                    observer.items_changed(vec![self.item_id.clone()])
                });
                Err(error)
            }
            Err(error) => self.fail(error),
        }
    }

    /// Leaves the item in the `Failed` state for `retry_lookup` and returns `error`.
    fn fail(&self, error: PaperError) -> Result<ItemRow> {
        tracing::warn!(doi = %self.doi, %error, "lookup failed");
        if let Err(status_error) = self
            .library
            .set_lookup_status(&self.item_id, LookupStatus::Failed)
        {
            tracing::warn!(item_id = %self.item_id, %status_error, "could not mark the lookup failed");
        }
        notify(&self.observer, |observer| {
            observer.lookup_progress(self.item_id.clone(), LookupStatus::Failed)
        });
        notify(&self.observer, |observer| {
            observer.items_changed(vec![self.item_id.clone()])
        });
        Err(error)
    }
}

const PDF_MIME: &str = "application/pdf";

/// The shortest time between two download progress events for one search.
pub const PDF_STEP_INTERVAL: Duration = Duration::from_millis(50);

enum PdfSearch {
    /// The item has a PDF already.
    Attached(AttachmentRow),
    /// The search is queued; the future resolves with the attached PDF.
    Running(BoxFuture<Result<AttachmentRow>>),
}

/// The part of a PDF search that runs on an engine thread: the requests, the
/// download, the file write, and the events.
#[derive(Clone)]
struct PdfJob {
    library: Arc<Library>,
    observer: SharedObserver,
    searches: PdfSearches,
    item_id: String,
}

impl PdfJob {
    fn run(
        &self,
        resolver: &Resolver,
        query: &PdfQuery,
        contact: &Contact,
    ) -> Result<AttachmentRow> {
        let mut last_download: Option<Instant> = None;
        let search = resolver.find_pdf(query, contact, &mut |step| {
            if let PdfStep::Downloading {
                received_bytes,
                total_bytes,
                ..
            } = &step
            {
                let finished = Some(*received_bytes) == *total_bytes;
                let now = Instant::now();
                if !finished && last_download.is_some_and(|last| now - last < PDF_STEP_INTERVAL) {
                    return;
                }
                last_download = Some(now);
            }
            notify(&self.observer, |observer| {
                observer.pdf_step(self.item_id.clone(), step)
            });
        });
        for record in &search.records {
            if let Err(error) =
                self.library
                    .put_source_record(&self.item_id, &record.source, &record.json)
            {
                tracing::warn!(%error, source = record.source, "could not keep a source record");
            }
        }
        let outcome = match search.result {
            Ok(found) => self
                .library
                .add_pdf(&self.item_id, &found.bytes, Some(&found.url)),
            Err(FetchError::NoPdf { .. }) => Err(PaperError::PdfNotFound {
                item_id: self.item_id.clone(),
            }),
            Err(error) => Err(PaperError::Network {
                message: error.to_string(),
            }),
        };
        self.finish();
        match &outcome {
            Ok(_) => {
                self.report(PdfStatus::Found);
                notify(&self.observer, |observer| {
                    observer.items_changed(vec![self.item_id.clone()])
                });
            }
            Err(PaperError::PdfNotFound { .. }) => self.report(PdfStatus::NotFound),
            Err(error) => {
                tracing::warn!(item_id = %self.item_id, %error, "PDF search failed");
                self.report(PdfStatus::Failed);
            }
        }
        outcome
    }

    fn report(&self, status: PdfStatus) {
        notify(&self.observer, |observer| {
            observer.pdf_progress(self.item_id.clone(), status)
        });
    }

    /// Lets a later search for the same item start.
    fn finish(&self) {
        self.searches.lock().unwrap().remove(&self.item_id);
    }
}

/// The name a PDF gets as a document: the title in its metadata, or else
/// its file name without the extension. Reads only the file's metadata.
pub fn pdf_title(path: impl AsRef<Path>) -> String {
    let path = path.as_ref();
    document_title(&std::fs::read(path).unwrap_or_default(), path)
}

/// Puts the bytes of `original` in the attachment's library copy when the
/// file changed since the last check and holds a complete PDF. A compiler
/// that is still writing leaves a file without its end, or one that changes
/// during the read; the next check reads it again. Returns true when the
/// copy changed.
fn refresh_copy(
    library: &Library,
    originals: &Originals,
    attachment_id: &str,
    original: &Path,
) -> Result<bool> {
    let stamp = |path: &Path| {
        let meta = path.metadata().ok()?;
        Some((meta.modified().ok()?, meta.len()))
    };
    let mut checked = originals.lock().unwrap();
    let Some(before) = stamp(original) else {
        return Ok(false);
    };
    if checked.get(attachment_id) == Some(&before) {
        return Ok(false);
    }
    let Ok(bytes) = std::fs::read(original) else {
        return Ok(false);
    };
    let complete = paper_fetch::is_pdf(&bytes)
        && bytes.trim_ascii_end().ends_with(b"%%EOF")
        && paper_identify::PdfFile::open(bytes.clone()).is_ok();
    if !complete || stamp(original) != Some(before) {
        return Ok(false);
    }
    let changed = library.replace_pdf(attachment_id, &bytes)?;
    checked.insert(attachment_id.to_string(), before);
    Ok(changed)
}

fn document_title(bytes: &[u8], path: &Path) -> String {
    paper_identify::PdfFile::open(bytes.to_vec())
        .ok()
        .and_then(|file| file.head(0).metadata_title())
        .or_else(|| {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().trim().to_string())
                .filter(|stem| !stem.is_empty())
        })
        .unwrap_or_else(|| "Untitled".to_string())
}

/// The canonical form of user input that `add_by_identifier` accepts
/// (`10.1038/nature14539` or `arXiv:1706.03762`), or `None` when the text is
/// neither a DOI nor an arXiv ID and should be treated as a search.
pub fn parse_identifier(text: &str) -> Option<String> {
    Identifier::parse(text).map(|identifier| identifier.to_string())
}

/// Whether the folder holds a Paper library (`library.db`).
pub fn is_library(path: impl AsRef<Path>) -> bool {
    Library::is_library(path)
}

/// Libraries opened on this machine, most recent first, from the platform
/// settings directory. Folders that no longer exist are left out.
pub fn recent_libraries() -> Vec<String> {
    match SettingsStore::default_dir() {
        Ok(dir) => recent_libraries_in(dir),
        Err(_) => Vec::new(),
    }
}

/// Like `recent_libraries` for a specific settings directory.
pub fn recent_libraries_in(settings_dir: impl AsRef<Path>) -> Vec<String> {
    SettingsStore::open(settings_dir)
        .recent_libraries()
        .into_iter()
        .filter(|path| is_library(path))
        .collect()
}
