//! End to end: the engine API over a real library folder and a scripted HTTP
//! client, the way the app uses it.

use std::sync::{Arc, Mutex};
use std::thread::{self, ThreadId};
use std::time::{Duration, Instant};

use lopdf::{Dictionary, Document, Object, dictionary};
use paper_engine::{
    AnnotationKind, CitationStyle, Creator, Engine, EngineObserver, EngineOptions, ExportedPdf,
    Identification, ItemFields, ItemKind, ItemQuery, LookupStatus, MetadataPatch, NewAnnotation,
    PagePoint, PageRect, PaperError, PdfStatus, PdfStep, Quad, ReaderTabs, ReferenceSource, Scope,
    Topic, TopicTags,
};
use paper_fetch::testing::FakeHttp;
use pollster::block_on;

const CROSSREF_DEEP_LEARNING: &str = "https://api.crossref.org/works/10.1038/nature14539";
const CROSSREF_ATTENTION: &str = "https://api.crossref.org/works/10.48550/arxiv.1706.03762";
const DOI_ORG_ATTENTION: &str = "https://doi.org/10.48550/arxiv.1706.03762";

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!(
        "{}/../paper-fetch/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap()
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Event {
    Items(Vec<String>),
    Collections,
    Tags,
    Lookup(String, LookupStatus),
    Pdf(String, PdfStatus),
    Step(String, PdfStep),
    TopicsAdded(String, Vec<String>),
}

/// Records every event with the thread it arrived on.
#[derive(Default)]
struct Recorder(Mutex<Vec<(Event, ThreadId)>>);

impl Recorder {
    fn take(&self) -> Vec<Event> {
        self.take_with_threads()
            .into_iter()
            .map(|(event, _)| event)
            .collect()
    }

    fn take_with_threads(&self) -> Vec<(Event, ThreadId)> {
        std::mem::take(&mut self.0.lock().unwrap())
    }

    fn push(&self, event: Event) {
        self.0.lock().unwrap().push((event, thread::current().id()));
    }
}

impl EngineObserver for Recorder {
    fn items_changed(&self, ids: Vec<String>) {
        self.push(Event::Items(ids));
    }
    fn collections_changed(&self) {
        self.push(Event::Collections);
    }
    fn tags_changed(&self) {
        self.push(Event::Tags);
    }
    fn lookup_progress(&self, item_id: String, status: LookupStatus) {
        self.push(Event::Lookup(item_id, status));
    }
    fn pdf_progress(&self, item_id: String, status: PdfStatus) {
        self.push(Event::Pdf(item_id, status));
    }
    fn pdf_step(&self, item_id: String, step: PdfStep) {
        self.push(Event::Step(item_id, step));
    }
    fn topics_added(&self, item_id: String, tags: Vec<String>) {
        self.push(Event::TopicsAdded(item_id, tags));
    }
}

struct Harness {
    _dir: tempfile::TempDir,
    engine: Engine,
    http: Arc<FakeHttp>,
    events: Arc<Recorder>,
}

fn harness() -> Harness {
    harness_with(true)
}

/// `manual_pdf_search: false` is what the app runs with: every added paper
/// starts a PDF search on its own.
fn harness_with(manual_pdf_search: bool) -> Harness {
    let dir = tempfile::tempdir().unwrap();
    let http = Arc::new(FakeHttp::new());
    http.route(
        CROSSREF_DEEP_LEARNING,
        200,
        fixture("crossref_nature14539.json"),
    );
    http.route(CROSSREF_ATTENTION, 404, b"Resource not found.".to_vec());
    http.route(DOI_ORG_ATTENTION, 200, fixture("csl_arxiv_1706_03762.json"));
    let engine = Engine::create_library_with(
        dir.path().join("Library"),
        EngineOptions {
            settings_dir: Some(dir.path().join("settings")),
            http: Some(http.clone()),
            manual_pdf_search,
            ..EngineOptions::default()
        },
    )
    .unwrap();
    let events = Arc::new(Recorder::default());
    engine.set_observer(events.clone());
    Harness {
        _dir: dir,
        engine,
        http,
        events,
    }
}

#[test]
fn adding_by_doi_shows_a_placeholder_then_the_looked_up_metadata() {
    let h = harness();
    let row = block_on(
        h.engine
            .add_by_identifier(" https://doi.org/10.1038/NATURE14539 "),
    )
    .unwrap();

    assert_eq!(row.title, "Deep learning");
    assert_eq!(row.authors, "LeCun et al.");
    assert_eq!(row.journal.as_deref(), Some("Nature"));
    assert_eq!(row.year, Some(2015));
    assert_eq!(row.doi.as_deref(), Some("10.1038/nature14539"));
    assert_eq!(row.kind, ItemKind::JournalArticle);
    assert_eq!(row.lookup_status, LookupStatus::Done);

    let events = h.events.take_with_threads();
    assert_eq!(
        events
            .iter()
            .map(|(event, _)| event.clone())
            .collect::<Vec<_>>(),
        vec![
            Event::Items(vec![row.id.clone()]),
            Event::Lookup(row.id.clone(), LookupStatus::Pending),
            Event::Lookup(row.id.clone(), LookupStatus::Done),
            Event::Items(vec![row.id.clone()]),
        ],
        "the app hears about the placeholder before the lookup runs"
    );
    let caller = thread::current().id();
    assert_eq!(
        events[0].1, caller,
        "the placeholder is announced before the call returns"
    );
    assert!(
        events[1..].iter().all(|(_, thread)| *thread != caller),
        "everything the lookup does happens on an engine thread, not where the future is polled"
    );
    let detail = h.engine.item_detail(&row.id).unwrap();
    assert_eq!(detail.fields.creators.len(), 3);
    assert_eq!(detail.fields.volume.as_deref(), Some("521"));
    assert_eq!(h.engine.list_items(&ItemQuery::default()).unwrap().len(), 1);

    let requests = h.http.requests();
    assert_eq!(requests.len(), 1);
    assert!(
        requests[0].headers["User-Agent"].starts_with("Paper/"),
        "{:?}",
        requests[0].headers
    );
}

#[test]
fn arxiv_ids_fall_back_to_doi_org_and_keep_the_arxiv_id() {
    let h = harness();
    let row = block_on(h.engine.add_by_identifier("arXiv:1706.03762v7")).unwrap();
    assert_eq!(row.title, "Attention Is All You Need");
    assert_eq!(row.kind, ItemKind::Preprint);
    let detail = h.engine.item_detail(&row.id).unwrap();
    assert_eq!(detail.fields.arxiv_id.as_deref(), Some("1706.03762v7"));
    assert_eq!(
        detail.fields.doi.as_deref(),
        Some("10.48550/arxiv.1706.03762")
    );
    assert_eq!(h.http.requests().len(), 2);
}

#[test]
fn bad_input_and_duplicates_are_reported_without_adding_anything() {
    let h = harness();
    assert_eq!(
        block_on(h.engine.add_by_identifier("attention is all you need")),
        Err(PaperError::InvalidIdentifier {
            text: "attention is all you need".into()
        })
    );
    let first = block_on(h.engine.add_by_identifier("10.1038/nature14539")).unwrap();
    h.events.take();
    assert_eq!(
        block_on(h.engine.add_by_identifier("doi:10.1038/nature14539")),
        Err(PaperError::Duplicate {
            doi: "10.1038/nature14539".into(),
            item_id: first.id.clone()
        }),
        "the app can select the existing item"
    );
    assert!(h.events.take().is_empty());
    assert_eq!(h.engine.list_items(&ItemQuery::default()).unwrap().len(), 1);
    assert_eq!(
        h.http.requests().len(),
        1,
        "a duplicate never hits the network"
    );
}

#[test]
fn a_failed_lookup_keeps_the_item_for_retry() {
    let h = harness();
    h.http.fail_with("offline");
    let error = block_on(h.engine.add_by_identifier("10.1038/nature14539")).unwrap_err();
    let PaperError::Lookup {
        doi,
        item_id,
        message,
    } = error
    else {
        panic!("unexpected error {error:?}");
    };
    assert_eq!(doi, "10.1038/nature14539");
    assert_eq!(message, "offline");

    let rows = h.engine.list_items(&ItemQuery::default()).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, item_id);
    assert_eq!(
        rows[0].title, "10.1038/nature14539",
        "the identifier stands in for the title"
    );
    assert_eq!(rows[0].lookup_status, LookupStatus::Failed);
    assert!(
        h.events
            .take()
            .contains(&Event::Lookup(item_id.clone(), LookupStatus::Failed))
    );

    h.http.recover();
    let row = block_on(h.engine.retry_lookup(&item_id)).unwrap();
    assert_eq!(row.id, item_id, "the same item is updated in place");
    assert_eq!(row.title, "Deep learning");
    assert_eq!(row.lookup_status, LookupStatus::Done);
    assert_eq!(h.engine.list_items(&ItemQuery::default()).unwrap().len(), 1);
}

#[test]
fn unknown_dois_are_metadata_not_found() {
    let h = harness();
    h.http.route(
        "https://api.crossref.org/works/10.9999/nothing",
        404,
        Vec::new(),
    );
    h.http
        .route("https://doi.org/10.9999/nothing", 404, Vec::new());
    let error = block_on(h.engine.add_by_identifier("10.9999/nothing")).unwrap_err();
    assert!(
        matches!(error, PaperError::MetadataNotFound { ref doi, .. } if doi == "10.9999/nothing"),
        "{error:?}"
    );
    assert_eq!(
        h.engine.list_items(&ItemQuery::default()).unwrap()[0].lookup_status,
        LookupStatus::Failed
    );
}

#[test]
fn delete_can_be_undone_and_the_app_is_told_what_changed() {
    let h = harness();
    let deep = block_on(h.engine.add_by_identifier("10.1038/nature14539")).unwrap();
    let attention = block_on(h.engine.add_by_identifier("1706.03762")).unwrap();
    let reading = h.engine.create_collection("Reading", None).unwrap();
    h.engine
        .add_to_collection(&reading, std::slice::from_ref(&deep.id))
        .unwrap();
    h.engine.set_tags(&deep.id, &["ml".into()]).unwrap();
    h.events.take();

    assert!(!h.engine.can_undo_delete());
    h.engine
        .delete_items(&[deep.id.clone(), "missing".into()])
        .unwrap();
    assert!(h.engine.can_undo_delete());
    assert_eq!(
        h.events.take(),
        vec![
            Event::Items(vec![deep.id.clone()]),
            Event::Collections,
            Event::Tags
        ]
    );
    let rows = h.engine.list_items(&ItemQuery::default()).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, attention.id);
    assert_eq!(h.engine.collection_tree().unwrap()[0].item_count, 0);
    assert!(
        h.engine.tags().unwrap().is_empty(),
        "a tag whose only paper is in the trash leaves the sidebar"
    );

    h.engine.delete_items(&["missing".into()]).unwrap();
    assert!(
        h.events.take().is_empty(),
        "deleting nothing is silent and not undoable"
    );

    assert_eq!(h.engine.undo_delete().unwrap(), vec![deep.id.clone()]);
    assert!(!h.engine.can_undo_delete());
    assert_eq!(
        h.events.take(),
        vec![
            Event::Items(vec![deep.id.clone()]),
            Event::Collections,
            Event::Tags
        ]
    );
    assert_eq!(h.engine.list_items(&ItemQuery::default()).unwrap().len(), 2);
    assert_eq!(h.engine.collection_tree().unwrap()[0].item_count, 1);
    let in_reading = ItemQuery {
        scope: Scope::Collection { id: reading },
        ..ItemQuery::default()
    };
    assert_eq!(h.engine.list_items(&in_reading).unwrap()[0].id, deep.id);
    assert_eq!(h.engine.undo_delete().unwrap(), Vec::<String>::new());
}

#[test]
fn re_adding_a_deleted_doi_restores_the_same_item() {
    let h = harness();
    let deep = block_on(h.engine.add_by_identifier("10.1038/nature14539")).unwrap();
    h.engine.save_note(&deep.id, "keep me").unwrap();
    h.engine
        .delete_items(std::slice::from_ref(&deep.id))
        .unwrap();

    assert!(h.engine.can_undo_delete());

    let again = block_on(h.engine.add_by_identifier("10.1038/nature14539")).unwrap();
    assert_eq!(again.id, deep.id);
    assert_eq!(h.engine.note(&deep.id).unwrap().as_deref(), Some("keep me"));
    assert_eq!(h.engine.list_items(&ItemQuery::default()).unwrap().len(), 1);
    assert_eq!(
        h.http.requests().len(),
        2,
        "the metadata is looked up again"
    );
    assert!(
        !h.engine.can_undo_delete(),
        "the item is back, so there is nothing left to undo"
    );
    assert_eq!(h.engine.undo_delete().unwrap(), Vec::<String>::new());
}

#[test]
fn a_doi_that_resolves_to_a_paper_already_in_the_library_leaves_no_junk_row() {
    let h = harness();
    let deep = block_on(h.engine.add_by_identifier("10.1038/nature14539")).unwrap();
    // Crossref answers an alias with the record of the canonical DOI.
    h.http.route(
        "https://api.crossref.org/works/10.1038/nature14539.alias",
        200,
        fixture("crossref_nature14539.json"),
    );
    h.events.take();

    let error = block_on(h.engine.add_by_identifier("10.1038/nature14539.alias")).unwrap_err();
    assert_eq!(
        error,
        PaperError::Duplicate {
            doi: "10.1038/nature14539".into(),
            item_id: deep.id.clone()
        },
        "the app can select the paper it already has"
    );
    let rows = h.engine.list_items(&ItemQuery::default()).unwrap();
    assert_eq!(rows.len(), 1, "no failed placeholder is left behind");
    assert_eq!(rows[0].id, deep.id);
    let events = h.events.take();
    let Event::Items(placeholder) = &events[0] else {
        panic!("{events:?}");
    };
    assert_ne!(placeholder[0], deep.id);
    assert_eq!(
        events.last(),
        Some(&Event::Items(placeholder.clone())),
        "the table is told to drop the placeholder"
    );
    assert!(
        !events.contains(&Event::Lookup(placeholder[0].clone(), LookupStatus::Failed)),
        "{events:?}"
    );
}

#[test]
fn a_lookup_says_it_started_before_it_asks_the_network() {
    let h = harness();
    h.http.hold();
    thread::scope(|scope| {
        let adding = scope.spawn(|| block_on(h.engine.add_by_identifier("10.1038/nature14539")));
        h.http.wait_for_held_request();
        let id = h
            .engine
            .list_items(&ItemQuery::default())
            .unwrap()
            .remove(0)
            .id;
        let events = h.events.take();
        h.http.release();
        adding.join().unwrap().unwrap();
        assert!(
            events.contains(&Event::Lookup(id, LookupStatus::Pending)),
            "the app can show the lookup while its request is out"
        );
    });
}

#[test]
fn deleting_an_item_while_its_lookup_runs_keeps_the_result_for_undo() {
    let h = harness();
    h.http.hold();
    let result = thread::scope(|scope| {
        let adding = scope.spawn(|| block_on(h.engine.add_by_identifier("10.1038/nature14539")));
        h.http.wait_for_held_request();
        let placeholder = h
            .engine
            .list_items(&ItemQuery::default())
            .unwrap()
            .remove(0);
        assert_eq!(placeholder.lookup_status, LookupStatus::Pending);
        h.engine
            .delete_items(std::slice::from_ref(&placeholder.id))
            .unwrap();
        h.http.release();
        adding.join().unwrap()
    });

    let row = result.expect("the lookup still completes");
    assert_eq!(row.title, "Deep learning");
    assert!(
        h.engine
            .list_items(&ItemQuery::default())
            .unwrap()
            .is_empty(),
        "the delete stands"
    );
    assert_eq!(h.engine.undo_delete().unwrap(), vec![row.id.clone()]);
    let restored = h
        .engine
        .list_items(&ItemQuery::default())
        .unwrap()
        .remove(0);
    assert_eq!(restored.title, "Deep learning");
    assert_eq!(restored.lookup_status, LookupStatus::Done);
    assert_eq!(
        h.engine
            .item_detail(&row.id)
            .unwrap()
            .fields
            .volume
            .as_deref(),
        Some("521")
    );
}

#[test]
fn closing_does_not_wait_for_the_network_and_silences_the_observer() {
    let h = harness();
    h.http.hold();
    let result = thread::scope(|scope| {
        let adding = scope.spawn(|| block_on(h.engine.add_by_identifier("10.1038/nature14539")));
        h.http.wait_for_held_request();
        h.events.take();

        let started = Instant::now();
        h.engine.close();
        assert!(
            started.elapsed() < Duration::from_millis(200),
            "close blocked for {:?} on a lookup that was waiting on the network",
            started.elapsed()
        );
        assert_eq!(
            h.engine.list_items(&ItemQuery::default()),
            Err(PaperError::Closed)
        );

        h.http.release();
        adding.join().unwrap()
    });
    assert_eq!(
        result.map(|row| row.title),
        Ok("Deep learning".to_string()),
        "the lookup that was already running finishes"
    );
    assert!(
        h.events.take().is_empty(),
        "nothing reaches the observer after close"
    );
}

#[test]
fn a_read_only_settings_directory_does_not_keep_the_library_closed() {
    let dir = tempfile::tempdir().unwrap();
    let not_a_dir = dir.path().join("settings");
    std::fs::write(&not_a_dir, b"a file where the settings folder should be").unwrap();
    let engine = Engine::create_library_with(
        dir.path().join("Library"),
        EngineOptions {
            settings_dir: Some(not_a_dir.clone()),
            http: Some(Arc::new(FakeHttp::new())),
            manual_pdf_search: true,
            ..EngineOptions::default()
        },
    )
    .expect("the library opens even if the recent list cannot be written");
    assert_eq!(engine.collection_tree().unwrap(), []);
    assert!(
        paper_engine::recent_libraries_in(&not_a_dir).is_empty(),
        "nothing was written"
    );
    assert!(matches!(
        engine.update_settings(engine.settings()),
        Err(PaperError::Settings { .. }) | Err(PaperError::Io { .. })
    ));
}

#[test]
fn retry_prefers_the_journal_doi_over_the_arxiv_id() {
    let h = harness();
    let attention = block_on(h.engine.add_by_identifier("arXiv:1706.03762v7")).unwrap();
    let again = block_on(h.engine.retry_lookup(&attention.id)).unwrap();
    assert_eq!(
        h.engine
            .item_detail(&again.id)
            .unwrap()
            .fields
            .arxiv_id
            .as_deref(),
        Some("1706.03762v7"),
        "with only the DataCite DOI, the retry goes by the arXiv ID the user typed"
    );

    let published = MetadataPatch {
        doi: Some("10.1038/nature14539".into()),
        ..MetadataPatch::default()
    };
    h.engine.update_metadata(&attention.id, &published).unwrap();
    let row = block_on(h.engine.retry_lookup(&attention.id)).unwrap();
    assert_eq!(row.id, attention.id);
    assert_eq!(
        row.title, "Deep learning",
        "the journal DOI the user set wins"
    );
    assert_eq!(row.doi.as_deref(), Some("10.1038/nature14539"));
}

#[test]
fn arxiv_dois_typed_as_dois_still_make_preprints() {
    let h = harness();
    h.http.fail_with("offline");
    let _ = block_on(h.engine.add_by_identifier("10.48550/arxiv.1706.03762"));
    let placeholder = h
        .engine
        .list_items(&ItemQuery::default())
        .unwrap()
        .remove(0);
    assert_eq!(placeholder.kind, ItemKind::Preprint);
    assert_eq!(placeholder.lookup_status, LookupStatus::Failed);
}

#[test]
fn edited_dois_are_normalized_and_the_rest_of_the_api_round_trips() {
    let h = harness();
    let deep = block_on(h.engine.add_by_identifier("10.1038/nature14539")).unwrap();
    h.events.take();

    let patch = MetadataPatch {
        doi: Some("https://doi.org/10.1038/NATURE14539".into()),
        ..MetadataPatch::default()
    };
    h.engine.update_metadata(&deep.id, &patch).unwrap();
    assert_eq!(
        h.engine
            .item_detail(&deep.id)
            .unwrap()
            .fields
            .doi
            .as_deref(),
        Some("10.1038/nature14539")
    );
    let bad = MetadataPatch {
        doi: Some("not a doi".into()),
        ..MetadataPatch::default()
    };
    assert!(matches!(
        h.engine.update_metadata(&deep.id, &bad),
        Err(PaperError::InvalidIdentifier { .. })
    ));
    let clear = MetadataPatch {
        doi: Some(String::new()),
        ..MetadataPatch::default()
    };
    h.engine.update_metadata(&deep.id, &clear).unwrap();
    assert_eq!(h.engine.item_detail(&deep.id).unwrap().fields.doi, None);

    let arxiv = MetadataPatch {
        arxiv_id: Some("arXiv:1706.03762v2".into()),
        ..MetadataPatch::default()
    };
    h.engine.update_metadata(&deep.id, &arxiv).unwrap();
    assert_eq!(
        h.engine
            .item_detail(&deep.id)
            .unwrap()
            .fields
            .arxiv_id
            .as_deref(),
        Some("1706.03762v2"),
        "an edited arXiv ID is normalized like a typed one"
    );
    let bad_arxiv = MetadataPatch {
        arxiv_id: Some("not an arxiv id".into()),
        ..MetadataPatch::default()
    };
    assert!(matches!(
        h.engine.update_metadata(&deep.id, &bad_arxiv),
        Err(PaperError::InvalidIdentifier { .. })
    ));

    let parent = h.engine.create_collection("Parent", None).unwrap();
    let child = h.engine.create_collection("Child", Some(&parent)).unwrap();
    h.engine.rename_collection(&child, "Kid").unwrap();
    h.engine.move_collection(&child, None, 0).unwrap();
    let names: Vec<String> = h
        .engine
        .collection_tree()
        .unwrap()
        .into_iter()
        .map(|node| node.name)
        .collect();
    assert_eq!(names, ["Kid", "Parent"]);
    h.engine.delete_collection(&parent).unwrap();
    assert_eq!(h.engine.collection_tree().unwrap().len(), 1);

    h.engine.set_tags(&deep.id, &["ml".into()]).unwrap();
    let tag = h.engine.tags().unwrap().remove(0);
    h.engine.set_tag_color(&tag.id, Some("#112233")).unwrap();
    assert_eq!(
        h.engine.tags().unwrap()[0].color.as_deref(),
        Some("#112233")
    );

    let mut settings = h.engine.settings();
    assert_eq!(settings.contact_email, "");
    settings.contact_email = "me@example.org".into();
    h.engine.update_settings(settings).unwrap();
    assert_eq!(h.engine.settings().contact_email, "me@example.org");

    let events = h.events.take();
    assert!(events.contains(&Event::Collections));
    assert!(events.contains(&Event::Tags));
    assert!(events.contains(&Event::Items(vec![deep.id.clone()])));
}

#[test]
fn the_contact_email_from_settings_goes_into_requests() {
    let h = harness();
    let mut settings = h.engine.settings();
    settings.contact_email = "me@example.org".into();
    h.engine.update_settings(settings).unwrap();
    h.http.route(
        "https://api.crossref.org/works/10.1038/nature14539?mailto=me@example.org",
        200,
        fixture("crossref_nature14539.json"),
    );
    block_on(h.engine.add_by_identifier("10.1038/nature14539")).unwrap();
    let request = h.http.requests().remove(0);
    assert!(request.url.ends_with("?mailto=me@example.org"));
    assert!(request.headers["User-Agent"].ends_with("mailto:me@example.org)"));
}

#[test]
fn libraries_are_remembered_and_reopen_with_their_data() {
    let dir = tempfile::tempdir().unwrap();
    let settings_dir = dir.path().join("settings");
    let options = || EngineOptions {
        settings_dir: Some(settings_dir.clone()),
        http: None,
        manual_pdf_search: true,
        ..EngineOptions::default()
    };
    let a = dir.path().join("A");
    let b = dir.path().join("B");

    assert!(paper_engine::recent_libraries_in(&settings_dir).is_empty());
    assert!(matches!(
        Engine::open_library_with(&a, options()),
        Err(PaperError::Library { .. })
    ));
    let engine = Engine::create_library_with(&a, options()).unwrap();
    let id = engine.create_collection("Kept", None).unwrap();
    engine.close();
    assert_eq!(engine.collection_tree(), Err(PaperError::Closed));
    assert_eq!(
        block_on(engine.add_by_identifier("10.1038/nature14539")),
        Err(PaperError::Closed)
    );
    drop(engine);

    Engine::create_library_with(&b, options()).unwrap().close();
    assert!(
        matches!(
            Engine::create_library_with(&a, options()),
            Err(PaperError::Library { .. })
        ),
        "never overwritten"
    );
    let reopened = Engine::open_library_with(&a, options()).unwrap();
    assert_eq!(reopened.collection_tree().unwrap()[0].id, id);
    assert_eq!(
        reopened.recent_libraries(),
        [
            a.to_string_lossy().into_owned(),
            b.to_string_lossy().into_owned()
        ],
        "most recent first"
    );
    assert!(paper_engine::is_library(&a));
    std::fs::remove_dir_all(&b).unwrap();
    assert_eq!(
        paper_engine::recent_libraries_in(&settings_dir),
        [a.to_string_lossy().into_owned()],
        "missing folders are left out"
    );
}

#[test]
fn favorites_are_listed_first_and_reported_as_changed() {
    let h = harness();
    let alpha = h
        .engine
        .create_item(&ItemFields {
            title: "Alpha".into(),
            ..ItemFields::default()
        })
        .unwrap();
    let second = h
        .engine
        .create_item(&ItemFields {
            title: "Beta".into(),
            ..ItemFields::default()
        })
        .unwrap();
    h.events.take();
    let by_title = ItemQuery {
        sort: paper_engine::SortColumn::Title,
        ascending: true,
        ..ItemQuery::default()
    };
    let titles = || -> Vec<String> {
        h.engine
            .list_items(&by_title)
            .unwrap()
            .into_iter()
            .map(|row| row.title)
            .collect()
    };
    assert_eq!(titles(), ["Alpha", "Beta"]);

    h.engine
        .set_favorite(std::slice::from_ref(&second.id), true)
        .unwrap();
    assert_eq!(h.events.take(), [Event::Items(vec![second.id.clone()])]);
    assert_eq!(titles(), ["Beta", "Alpha"]);
    h.engine
        .set_favorite(std::slice::from_ref(&second.id), true)
        .unwrap();
    assert!(
        h.events.take().is_empty(),
        "nothing changed, nothing reported"
    );

    h.engine
        .set_favorite(std::slice::from_ref(&second.id), false)
        .unwrap();
    assert_eq!(titles(), ["Alpha", "Beta"]);
    let rows = h.engine.list_items(&by_title).unwrap();
    assert_eq!(rows[0].id, alpha.id);
    assert!(!rows[1].favorite);
}

#[test]
fn pinned_tabs_are_remembered_per_library() {
    let dir = tempfile::tempdir().unwrap();
    let options = || EngineOptions {
        settings_dir: Some(dir.path().join("settings")),
        http: None,
        manual_pdf_search: true,
        ..EngineOptions::default()
    };
    let a = Engine::create_library_with(dir.path().join("A"), options()).unwrap();
    let b = Engine::create_library_with(dir.path().join("B"), options()).unwrap();
    a.set_pinned_tabs(vec!["one".into(), "two".into()]).unwrap();
    assert!(b.pinned_tabs().is_empty());
    // B saving its layout keeps A's pins.
    b.update_settings(b.settings()).unwrap();
    a.close();
    b.close();

    let reopened = Engine::open_library_with(dir.path().join("A"), options()).unwrap();
    assert_eq!(reopened.pinned_tabs(), ["one", "two"]);
}

const ARXIV_PDF_ATTENTION: &str = "https://arxiv.org/pdf/1706.03762v7";
const OPENALEX_DEEP_LEARNING: &str =
    "https://api.openalex.org/works/https://doi.org/10.1038/nature14539";

/// Waits until the observer has seen `event`, then returns everything so far.
fn wait_for(events: &Recorder, event: &Event) -> Vec<Event> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut seen = Vec::new();
    loop {
        seen.extend(events.take());
        if seen.contains(event) {
            return seen;
        }
        assert!(
            Instant::now() < deadline,
            "never saw {event:?}, only {seen:?}"
        );
        thread::sleep(Duration::from_millis(10));
    }
}

fn pdf_response(body: &[u8]) -> paper_fetch::Response {
    paper_fetch::Response {
        status: 200,
        body: body.to_vec(),
        content_type: Some("application/pdf".into()),
        retry_after: None,
    }
}

#[test]
fn adding_a_paper_downloads_its_open_access_pdf_on_its_own() {
    let h = harness_with(false);
    h.http.route_responses(
        ARXIV_PDF_ATTENTION,
        vec![pdf_response(b"%PDF-1.5 attention")],
    );

    let row = block_on(h.engine.add_by_identifier("arXiv:1706.03762v7")).unwrap();
    assert!(
        !row.has_pdf,
        "add returns with the metadata, before the PDF"
    );

    let events = wait_for(&h.events, &Event::Pdf(row.id.clone(), PdfStatus::Found));
    let pdf_events: Vec<&Event> = events
        .iter()
        .filter(|event| matches!(event, Event::Pdf(..)))
        .collect();
    assert_eq!(
        pdf_events,
        [
            &Event::Pdf(row.id.clone(), PdfStatus::Searching),
            &Event::Pdf(row.id.clone(), PdfStatus::Found)
        ]
    );
    let detail = h.engine.item_detail(&row.id).unwrap();
    assert_eq!(detail.attachments.len(), 1);
    let file = h.engine.attachment_file(&detail.attachments[0].id).unwrap();
    assert!(
        file.path.ends_with("/Attention Is All You Need.pdf"),
        "{}",
        file.path
    );
    assert_eq!(std::fs::read(&file.path).unwrap(), b"%PDF-1.5 attention");
    assert_eq!((file.last_page, file.last_zoom), (None, None));
    assert!(h.engine.list_items(&ItemQuery::default()).unwrap()[0].has_pdf);
    assert_eq!(
        h.engine
            .list_items(&ItemQuery {
                scope: Scope::NoPdf,
                ..ItemQuery::default()
            })
            .unwrap()
            .len(),
        0
    );
    assert_eq!(
        block_on(h.engine.find_pdf(&row.id)).unwrap().id,
        file.id,
        "searching again returns the PDF it has"
    );
    assert_eq!(
        h.http
            .requests()
            .iter()
            .filter(|request| request.url == ARXIV_PDF_ATTENTION)
            .count(),
        1
    );
}

fn checking(item_id: &str, source: &str) -> Event {
    Event::Step(
        item_id.to_string(),
        PdfStep::Checking {
            source: source.into(),
        },
    )
}

#[test]
fn closed_papers_report_no_pdf_and_offline_searches_can_be_retried() {
    let h = harness();
    h.http.route(
        OPENALEX_DEEP_LEARNING,
        200,
        br#"{"open_access":{"is_oa":false},"best_oa_location":null,"locations":[]}"#.to_vec(),
    );
    let row = block_on(h.engine.add_by_identifier("10.1038/nature14539")).unwrap();
    h.events.take();

    assert_eq!(
        block_on(h.engine.find_pdf(&row.id)),
        Err(PaperError::PdfNotFound {
            item_id: row.id.clone()
        })
    );
    assert_eq!(
        h.events.take(),
        [
            Event::Pdf(row.id.clone(), PdfStatus::Searching),
            checking(&row.id, "openalex"),
            Event::Pdf(row.id.clone(), PdfStatus::NotFound)
        ]
    );

    h.http.fail_with("offline");
    assert!(matches!(
        block_on(h.engine.find_pdf(&row.id)),
        Err(PaperError::Network { .. })
    ));
    assert_eq!(
        h.events.take().last(),
        Some(&Event::Pdf(row.id.clone(), PdfStatus::Failed))
    );

    h.http.recover();
    h.http.route(
        OPENALEX_DEEP_LEARNING,
        200,
        br#"{"best_oa_location":{"pdf_url":"https://example.org/deep.pdf"},"locations":[]}"#
            .to_vec(),
    );
    h.http.route_responses(
        "https://example.org/deep.pdf",
        vec![pdf_response(b"%PDF-1.3")],
    );
    let attached = block_on(h.engine.find_pdf(&row.id)).unwrap();
    assert_eq!(attached.item_id, row.id);
    assert_eq!(
        h.events.take(),
        [
            Event::Pdf(row.id.clone(), PdfStatus::Searching),
            checking(&row.id, "openalex"),
            Event::Step(
                row.id.clone(),
                PdfStep::Downloading {
                    source: "openalex".into(),
                    received_bytes: 8,
                    total_bytes: Some(8),
                }
            ),
            Event::Pdf(row.id.clone(), PdfStatus::Found),
            Event::Items(vec![row.id.clone()]),
        ]
    );
}

#[test]
fn one_item_has_one_pdf_search_at_a_time() {
    let h = harness();
    h.http.route(
        OPENALEX_DEEP_LEARNING,
        200,
        br#"{"best_oa_location":{"pdf_url":"https://example.org/deep.pdf"},"locations":[]}"#
            .to_vec(),
    );
    h.http.route_responses(
        "https://example.org/deep.pdf",
        vec![pdf_response(b"%PDF-1.3")],
    );
    let row = block_on(h.engine.add_by_identifier("10.1038/nature14539")).unwrap();

    h.http.hold();
    thread::scope(|scope| {
        let first = scope.spawn(|| block_on(h.engine.find_pdf(&row.id)));
        h.http.wait_for_held_request();
        assert!(matches!(
            block_on(h.engine.find_pdf(&row.id)),
            Err(PaperError::Library { .. })
        ));
        h.http.release();
        assert!(first.join().unwrap().is_ok());
    });
    assert_eq!(h.engine.item_detail(&row.id).unwrap().attachments.len(), 1);
}

#[test]
fn attached_files_are_copied_and_reading_positions_are_kept() {
    let h = harness();
    let row = block_on(h.engine.add_by_identifier("10.1038/nature14539")).unwrap();
    let outside = h._dir.path().join("Downloads");
    std::fs::create_dir_all(&outside).unwrap();
    let html = outside.join("page.pdf");
    std::fs::write(&html, b"<!DOCTYPE html>").unwrap();
    let pdf = outside.join("lecun.pdf");
    std::fs::write(&pdf, b"%PDF-1.4 deep").unwrap();
    h.events.take();

    assert_eq!(
        block_on(h.engine.attach_file(&row.id, html.to_str().unwrap())),
        Err(PaperError::NotPdf {
            path: html.display().to_string()
        })
    );
    let attached = block_on(h.engine.attach_file(&row.id, pdf.to_str().unwrap())).unwrap();
    assert_eq!(h.events.take(), [Event::Items(vec![row.id.clone()])]);
    assert!(pdf.exists(), "the original stays where it was");
    let file = h.engine.attachment_file(&attached.id).unwrap();
    assert_ne!(file.path, pdf.display().to_string());
    assert!(
        file.path
            .starts_with(&h.engine.library_path().display().to_string())
    );
    assert_eq!(std::fs::read(&file.path).unwrap(), b"%PDF-1.4 deep");

    let unread = ItemQuery {
        scope: Scope::Unread,
        ..ItemQuery::default()
    };
    assert_eq!(h.engine.list_items(&unread).unwrap().len(), 1);
    h.engine.set_reading_position(&attached.id, 2, 1.5).unwrap();
    assert_eq!(
        h.events.take(),
        [Event::Items(vec![row.id.clone()])],
        "the first open takes the paper out of Unread"
    );
    h.engine.set_reading_position(&attached.id, 3, 1.5).unwrap();
    assert!(h.events.take().is_empty(), "later page turns are quiet");
    assert_eq!(h.engine.list_items(&unread).unwrap().len(), 0);
    let file = h.engine.attachment_file(&attached.id).unwrap();
    assert_eq!((file.last_page, file.last_zoom), (Some(3), Some(1.5)));

    // Mark as Read keeps the page the reader saved.
    let ids = std::slice::from_ref(&row.id);
    h.engine.set_read(ids, true).unwrap();
    assert!(h.events.take().is_empty(), "it was read already");
    let page = || h.engine.attachment_file(&attached.id).unwrap().last_page;
    assert_eq!(page(), Some(3));
    h.engine.set_read(ids, false).unwrap();
    assert_eq!(h.events.take(), [Event::Items(vec![row.id.clone()])]);
    assert_eq!(h.engine.list_items(&unread).unwrap().len(), 1);
    assert_eq!(page(), None, "unread forgets the page");
    h.engine.set_read(ids, true).unwrap();
    assert_eq!(h.events.take(), [Event::Items(vec![row.id.clone()])]);
    assert_eq!(h.engine.list_items(&unread).unwrap().len(), 0);
    assert_eq!(page(), Some(0), "read starts at the first page");

    // A paper without a PDF has nothing to open, so it stays unread.
    let manuscript = h
        .engine
        .create_item(&ItemFields {
            title: "Manuscript".into(),
            ..ItemFields::default()
        })
        .unwrap();
    h.events.take();
    h.engine
        .set_read(std::slice::from_ref(&manuscript.id), true)
        .unwrap();
    assert!(h.events.take().is_empty());
    assert_eq!(h.engine.list_items(&unread).unwrap().len(), 1);
}

#[test]
fn a_typed_in_manuscript_needs_only_a_title_and_never_goes_online() {
    // The app's settings: an added paper would search for a PDF on its own.
    let h = harness_with(false);
    let blank = ItemFields {
        title: "  \n ".into(),
        ..ItemFields::default()
    };
    assert!(matches!(
        h.engine.create_item(&blank),
        Err(PaperError::Library { .. })
    ));

    let draft = ItemFields {
        title: "  Diffusion for tiny datasets \n".into(),
        abstract_text: Some("We show it works.".into()),
        ..ItemFields::default()
    };
    let row = h.engine.create_item(&draft).unwrap();
    assert_eq!(row.title, "Diffusion for tiny datasets");
    assert_eq!(row.lookup_status, LookupStatus::Done);
    assert!(!row.has_pdf);
    assert_eq!(h.events.take(), [Event::Items(vec![row.id.clone()])]);
    let detail = h.engine.item_detail(&row.id).unwrap();
    assert_eq!(detail.fields.kind, Some(ItemKind::Other));
    assert_eq!(
        detail.fields.abstract_text.as_deref(),
        Some("We show it works.")
    );
    assert_eq!((detail.fields.doi, detail.fields.arxiv_id), (None, None));
    let no_pdf = ItemQuery {
        scope: Scope::NoPdf,
        ..ItemQuery::default()
    };
    assert_eq!(h.engine.list_items(&no_pdf).unwrap().len(), 1);

    let pdf = h._dir.path().join("draft.pdf");
    std::fs::write(&pdf, b"%PDF-1.7 draft").unwrap();
    block_on(h.engine.attach_file(&row.id, pdf.to_str().unwrap())).unwrap();
    assert!(h.engine.list_items(&no_pdf).unwrap().is_empty());
    assert!(
        h.http.requests().is_empty(),
        "no lookup and no PDF search for a typed-in paper"
    );

    // Identifiers typed in are normalized and checked like edited ones.
    let published = ItemFields {
        title: "Deep learning".into(),
        doi: Some(" https://doi.org/10.1038/NATURE14539 ".into()),
        arxiv_id: Some(String::new()),
        ..ItemFields::default()
    };
    let row = h.engine.create_item(&published).unwrap();
    assert_eq!(row.doi.as_deref(), Some("10.1038/nature14539"));
    assert_eq!(h.engine.item_detail(&row.id).unwrap().fields.arxiv_id, None);
    assert!(matches!(
        h.engine.create_item(&published),
        Err(PaperError::Duplicate { item_id, .. }) if item_id == row.id
    ));
    let bad = ItemFields {
        title: "Bad".into(),
        doi: Some("not a doi".into()),
        ..ItemFields::default()
    };
    assert!(matches!(
        h.engine.create_item(&bad),
        Err(PaperError::InvalidIdentifier { .. })
    ));
    assert!(h.http.requests().is_empty());
}

#[test]
fn an_opened_pdf_becomes_a_document_offline_until_it_gets_a_doi() {
    let h = harness_with(false);
    // The page prints a DOI, but a file the user opens is not identified.
    let path = write_pdf(h._dir.path(), "Draft v3.pdf", &deep_learning_page(true));
    let original = std::fs::read(&path).unwrap();

    let opened = block_on(h.engine.open_pdf(path.to_str().unwrap())).unwrap();
    assert!(opened.added);
    let row = &opened.item;
    assert_eq!(row.kind, ItemKind::Document);
    assert_eq!(
        row.title, "Draft v3",
        "named after the file without a metadata title"
    );
    assert_eq!(
        paper_engine::pdf_title(&path),
        "Draft v3",
        "the New Document form names it the same"
    );
    assert_eq!(row.lookup_status, LookupStatus::Done);
    assert!(row.has_pdf && row.pdf_id.is_some());
    assert!(
        h.http.requests().is_empty(),
        "nothing is looked up or searched"
    );
    assert_eq!(h.events.take(), [Event::Items(vec![row.id.clone()])]);
    assert_eq!(
        std::fs::read(&path).unwrap(),
        original,
        "the file is untouched"
    );

    // The same file, wherever it is, opens the same paper.
    let copy = h._dir.path().join("copy.pdf");
    std::fs::copy(&path, &copy).unwrap();
    let again = block_on(h.engine.open_pdf(copy.to_str().unwrap())).unwrap();
    assert!(!again.added);
    assert_eq!(again.item.id, row.id);
    assert_eq!(h.engine.list_items(&ItemQuery::default()).unwrap().len(), 1);
    let other = h._dir.path().join("notes.pdf");
    std::fs::write(&other, b"not a pdf").unwrap();
    assert!(matches!(
        block_on(h.engine.open_pdf(other.to_str().unwrap())),
        Err(PaperError::NotPdf { .. })
    ));

    // Once published, its DOI makes it a paper with the registered details.
    h.engine
        .update_metadata(
            &row.id,
            &MetadataPatch {
                doi: Some("10.1038/nature14539".into()),
                ..MetadataPatch::default()
            },
        )
        .unwrap();
    let published = block_on(h.engine.retry_lookup(&row.id)).unwrap();
    assert_eq!(published.kind, ItemKind::JournalArticle);
    assert_eq!(published.title, "Deep learning");
    assert!(published.has_pdf, "the PDF stays");
}

#[test]
fn one_file_makes_one_document_even_after_it_is_compiled_again() {
    let h = harness();
    let path = write_pdf(
        h._dir.path(),
        "Revision letter.pdf",
        "# Revision letter\n\nDear editor.",
    );
    let file = path.to_str().unwrap().to_string();

    // Opening the file twice at once, as two open events at launch do.
    let (first, second) = thread::scope(|scope| {
        let a = scope.spawn(|| block_on(h.engine.open_pdf(&file)));
        let b = scope.spawn(|| block_on(h.engine.open_pdf(&file)));
        (a.join().unwrap().unwrap(), b.join().unwrap().unwrap())
    });
    assert_eq!(first.item.id, second.item.id);
    assert!(first.added != second.added, "one of them added it");
    let id = first.item.id;
    assert_eq!(
        first.item.pdf_original.as_deref(),
        Some(file.as_str()),
        "the library remembers the file it copied"
    );

    // A compiler writes new bytes to the same path: a new date and /ID.
    write_pdf(
        h._dir.path(),
        "Revision letter.pdf",
        "# Revision letter\n\nDear editor, again.",
    );
    let again = block_on(h.engine.open_pdf(&file)).unwrap();
    assert_eq!(again.item.id, id, "the draft opens its document");
    assert!(
        !again.added && again.changed,
        "and the library's copy takes the new bytes"
    );

    // Importing or dropping it on the library finds it too.
    assert!(matches!(
        block_on(h.engine.import_pdf(&file)),
        Err(PaperError::Duplicate { item_id, .. }) if item_id == id
    ));
    let documents = ItemQuery {
        scope: Scope::Documents,
        ..ItemQuery::default()
    };
    assert_eq!(h.engine.list_items(&documents).unwrap().len(), 1);
    assert_eq!(h.engine.list_items(&ItemQuery::default()).unwrap().len(), 1);
    assert!(h.http.requests().is_empty(), "nothing was looked up");
}

#[test]
fn pages_are_counted_once_and_again_when_a_draft_changes() {
    let h = harness();
    let path = write_pdf(h._dir.path(), "Draft.pdf", "# Draft\n\nFirst version.");
    let file = path.to_str().unwrap().to_string();
    let item = block_on(h.engine.open_pdf(&file)).unwrap().item;
    assert_eq!(item.page_count, None);
    // Something that only starts like a PDF cannot be read.
    let broken = h._dir.path().join("broken.pdf");
    std::fs::write(&broken, b"%PDF-1.7\nnot a document").unwrap();
    let other = h
        .engine
        .create_item(&ItemFields {
            title: "Broken".into(),
            ..ItemFields::default()
        })
        .unwrap();
    block_on(h.engine.attach_file(&other.id, broken.to_str().unwrap())).unwrap();
    h.events.take();

    assert_eq!(block_on(h.engine.count_pages()).unwrap(), 2);
    let pages = |id: &str| {
        let rows = h.engine.list_items(&ItemQuery::default()).unwrap();
        rows.iter().find(|row| row.id == id).unwrap().page_count
    };
    assert_eq!((pages(&item.id), pages(&other.id)), (Some(1), Some(0)));
    let mut told: Vec<String> = h
        .events
        .take()
        .into_iter()
        .flat_map(|event| match event {
            Event::Items(ids) => ids,
            _ => Vec::new(),
        })
        .collect();
    told.sort();
    let mut both = vec![item.id.clone(), other.id.clone()];
    both.sort();
    assert_eq!(told, both);
    assert_eq!(block_on(h.engine.count_pages()).unwrap(), 0, "counted once");
    assert!(h.events.take().is_empty());

    // The draft grows to several pages: its count is taken again.
    let long =
        "# Draft\n\n".to_string() + &"A long paragraph of the second version.\n\n".repeat(400);
    write_pdf(h._dir.path(), "Draft.pdf", &long);
    assert!(block_on(h.engine.refresh_document(item.pdf_id.as_deref().unwrap())).unwrap());
    assert_eq!(pages(&item.id), None);
    assert_eq!(block_on(h.engine.count_pages()).unwrap(), 1);
    assert!(pages(&item.id).unwrap() > 1, "{:?} pages", pages(&item.id));
}

#[test]
fn a_document_copy_follows_its_original_and_keeps_its_highlights() {
    let h = harness();
    let path = write_pdf(h._dir.path(), "Draft.pdf", "# Draft\n\nFirst version.");
    let file = path.to_str().unwrap().to_string();
    let item = block_on(h.engine.open_pdf(&file)).unwrap().item;
    let pdf = item.pdf_id.clone().unwrap();
    let copy = std::path::PathBuf::from(h.engine.attachment_file(&pdf).unwrap().path);
    h.engine
        .create_annotation(&paper_engine::NewAnnotation {
            attachment_id: pdf.clone(),
            kind: paper_engine::AnnotationKind::Note,
            page_index: 0,
            quads: Vec::new(),
            rect: Some(paper_engine::PageRect {
                x0: 10.,
                y0: 10.,
                x1: 30.,
                y1: 30.,
            }),
            color: "#FFE58A".into(),
            selected_text: None,
            comment: Some("Fix this".into()),
            text_before: None,
            text_after: None,
        })
        .unwrap();
    // A paper copied from a file keeps its copy when the file changes.
    let paper = h
        .engine
        .create_item(&ItemFields {
            kind: Some(ItemKind::JournalArticle),
            title: "A paper".into(),
            ..ItemFields::default()
        })
        .unwrap();
    let download = write_pdf(h._dir.path(), "paper.pdf", "# A paper\n\nPublished.");
    block_on(h.engine.attach_file(&paper.id, download.to_str().unwrap())).unwrap();
    let paper_copy = std::fs::read(
        h.engine
            .attachment_file(&h.engine.item_detail(&paper.id).unwrap().attachments[0].id)
            .unwrap()
            .path,
    )
    .unwrap();
    assert!(block_on(h.engine.refresh_documents()).unwrap().is_empty());

    write_pdf(
        h._dir.path(),
        "Draft.pdf",
        "# Draft\n\nSecond version, much longer.",
    );
    write_pdf(
        h._dir.path(),
        "paper.pdf",
        "# Another paper\n\nSaved over it.",
    );
    assert_eq!(
        block_on(h.engine.refresh_documents()).unwrap(),
        std::slice::from_ref(&pdf)
    );
    assert_eq!(std::fs::read(&copy).unwrap(), std::fs::read(&path).unwrap());
    let text = block_on(h.engine.pdf_text(&pdf, 0, 10_000)).unwrap();
    assert!(text.pages[0].text.contains("Second version"));
    assert_eq!(
        h.engine.annotations(&pdf).unwrap()[0].comment.as_deref(),
        Some("Fix this")
    );
    assert_eq!(
        h.engine.item_detail(&item.id).unwrap().attachments[0].id,
        pdf,
        "the highlights stay on the same attachment"
    );
    let paper_pdf = &h.engine.item_detail(&paper.id).unwrap().attachments[0];
    assert_eq!(
        std::fs::read(h.engine.attachment_file(&paper_pdf.id).unwrap().path).unwrap(),
        paper_copy,
        "a paper's copy stays"
    );
    assert!(
        !block_on(h.engine.refresh_document(&pdf)).unwrap(),
        "nothing changed since"
    );

    // A compiler still writing leaves a PDF without its end.
    let second = std::fs::read(&path).unwrap();
    let third = write_pdf(h._dir.path(), "Third.pdf", "# Draft\n\nThird version.");
    let third = std::fs::read(third).unwrap();
    std::fs::write(&path, &third[..third.len() / 2]).unwrap();
    assert!(!block_on(h.engine.refresh_document(&pdf)).unwrap());
    assert_eq!(std::fs::read(&copy).unwrap(), second);
    std::fs::write(&path, &third).unwrap();
    assert!(block_on(h.engine.refresh_document(&pdf)).unwrap());
    assert_eq!(std::fs::read(&copy).unwrap(), third);

    // An original that is gone leaves the copy as it is.
    std::fs::remove_file(&path).unwrap();
    assert!(block_on(h.engine.refresh_documents()).unwrap().is_empty());
    assert_eq!(std::fs::read(&copy).unwrap(), third);
    assert_eq!(h.engine.list_items(&ItemQuery::default()).unwrap().len(), 2);
}

#[test]
fn duplicates_merge_into_the_oldest_with_their_highlights_and_notes() {
    let h = harness();
    let path = write_pdf(h._dir.path(), "Draft.pdf", "# Draft\n\nSome text.");
    let document = |title: &str| ItemFields {
        kind: Some(ItemKind::Document),
        title: title.into(),
        ..ItemFields::default()
    };
    // Two items with one file, as opens before this build made them.
    let keep = h.engine.create_item(&document("Draft")).unwrap().id;
    let copy = h.engine.create_item(&document("Draft copy")).unwrap().id;
    let other = h.engine.create_item(&document("Other")).unwrap().id;
    for id in [&keep, &copy] {
        block_on(h.engine.attach_file(id, path.to_str().unwrap())).unwrap();
    }
    let pdf_of = |id: &str| h.engine.item_detail(id).unwrap().attachments[0].id.clone();
    h.engine.save_note(&keep, "First thoughts.").unwrap();
    h.engine.save_note(&copy, "Later thoughts.").unwrap();
    h.engine.set_tags(&copy, &["draft".to_string()]).unwrap();
    h.engine
        .create_annotation(&paper_engine::NewAnnotation {
            attachment_id: pdf_of(&copy),
            kind: paper_engine::AnnotationKind::Note,
            page_index: 0,
            quads: Vec::new(),
            rect: Some(paper_engine::PageRect {
                x0: 10.,
                y0: 10.,
                x1: 30.,
                y1: 30.,
            }),
            color: "#FFE58A".into(),
            selected_text: None,
            comment: Some("Fix this".into()),
            text_before: None,
            text_after: None,
        })
        .unwrap();

    assert_eq!(
        h.engine.duplicate_groups().unwrap(),
        [vec![keep.clone(), copy.clone()]]
    );
    let groups = h.engine.duplicate_groups().unwrap();
    assert_eq!(h.engine.merge_duplicates(&groups).unwrap(), 1);

    let kept = h.engine.item_detail(&keep).unwrap();
    assert_eq!(
        kept.note.as_deref(),
        Some("First thoughts.\n\n---\n\nLater thoughts.")
    );
    assert_eq!(
        kept.tags
            .iter()
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>(),
        ["draft"]
    );
    let notes = h.engine.annotations(&pdf_of(&keep)).unwrap();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].comment.as_deref(), Some("Fix this"));
    let ids: Vec<String> = h
        .engine
        .list_items(&ItemQuery::default())
        .unwrap()
        .into_iter()
        .map(|item| item.id)
        .collect();
    assert!(ids.contains(&keep) && ids.contains(&other) && !ids.contains(&copy));
    assert!(h.engine.duplicate_groups().unwrap().is_empty());

    // The merged copy is in the trash, not gone.
    assert_eq!(h.engine.undo_delete().unwrap(), [copy]);
}

#[test]
fn a_pdf_nothing_identified_can_be_kept_as_a_document() {
    let h = harness();
    let path = write_pdf(h._dir.path(), "draft.pdf", &deep_learning_page(false));
    let unknown = block_on(h.engine.import_pdf(path.to_str().unwrap())).unwrap();
    assert_eq!(unknown.item.lookup_status, LookupStatus::Failed);

    h.engine
        .update_metadata(
            &unknown.item.id,
            &MetadataPatch {
                kind: Some(ItemKind::Document),
                ..MetadataPatch::default()
            },
        )
        .unwrap();
    let detail = h.engine.item_detail(&unknown.item.id).unwrap();
    assert_eq!(detail.fields.kind, Some(ItemKind::Document));
    assert_eq!(detail.lookup_status, LookupStatus::Done);
}

// ----- import_pdf -----

const CROSSREF_TEN_RULES: &str = "https://api.crossref.org/works/10.1371/journal.pcbi.1005619";

/// Writes a one page PDF from Markdown, the way a paper's first page looks to
/// the text extractor: the `#` heading is the largest text.
fn write_pdf(dir: &std::path::Path, name: &str, markdown: &str) -> std::path::PathBuf {
    let mut pdf = pdf_oxide::api::PdfBuilder::new()
        .from_markdown(markdown)
        .unwrap();
    let path = dir.join(name);
    std::fs::write(&path, pdf.to_bytes().unwrap()).unwrap();
    path
}

fn deep_learning_page(with_doi: bool) -> String {
    format!(
        "# Deep learning\n\nYann LeCun, Yoshua Bengio, Geoffrey Hinton\n\n\
         Deep learning allows computational models that are composed of multiple \
         processing layers to learn representations of data.\n\n{}\
         ## References\n\n1. Hinton, G. A fast learning algorithm. doi:10.1162/neco.2006.18.7.1527\n",
        if with_doi {
            "Nature 521, 436-444 (2015). https://doi.org/10.1038/nature14539\n\n"
        } else {
            ""
        }
    )
}

fn model_answer(doi: &str, title: &str) -> Vec<u8> {
    let answer = serde_json::json!({
        "doi": doi, "arxiv_id": null, "title": title, "first_author_family_name": "LeCun"
    });
    serde_json::json!({"content": [{"type": "text", "text": answer.to_string()}]})
        .to_string()
        .into_bytes()
}

#[test]
fn a_pdf_that_prints_its_doi_is_filed_under_that_paper() {
    let h = harness();
    let path = write_pdf(h._dir.path(), "lecun2015.pdf", &deep_learning_page(true));
    let original = std::fs::read(&path).unwrap();

    let imported = block_on(h.engine.import_pdf(path.to_str().unwrap())).unwrap();

    assert_eq!(imported.identification, Identification::FileText);
    let row = &imported.item;
    assert_eq!(row.title, "Deep learning");
    assert_eq!(row.doi.as_deref(), Some("10.1038/nature14539"));
    assert_eq!(row.lookup_status, LookupStatus::Done);
    assert!(row.has_pdf);
    let detail = h.engine.item_detail(&row.id).unwrap();
    assert_eq!(detail.attachments.len(), 1);
    let file = h.engine.attachment_file(&detail.attachments[0].id).unwrap();
    assert!(file.path.ends_with("/Deep learning.pdf"), "{}", file.path);
    assert_eq!(std::fs::read(&file.path).unwrap(), original);
    assert_eq!(
        std::fs::read(&path).unwrap(),
        original,
        "the dropped file is untouched"
    );

    assert!(
        h.http.requests().iter().all(|r| r.method == "GET"),
        "no model without a key"
    );
    assert!(
        !h.http.requests().iter().any(|r| r.url.contains("neco")),
        "cited DOIs after the references heading are never looked up"
    );
    let events = h.events.take();
    assert_eq!(
        events.first(),
        Some(&Event::Items(vec![row.id.clone()])),
        "the row shows at once"
    );
    assert!(events.contains(&Event::Lookup(row.id.clone(), LookupStatus::Pending)));
    assert_eq!(
        &events[events.len() - 2..],
        &[
            Event::Lookup(row.id.clone(), LookupStatus::Done),
            Event::Items(vec![row.id.clone()])
        ]
    );
}

#[test]
fn a_pdf_without_a_doi_is_found_by_its_title() {
    let h = harness();
    let title = "Ten simple rules for structuring papers";
    h.http.route(
        &paper_fetch::title_search_url(title, None),
        200,
        serde_json::json!({"message": {"items": [
            {"DOI": "10.1371/journal.pcbi.1005619.s001", "title": [title], "type": "component"},
            {"DOI": "10.1371/JOURNAL.PCBI.1005619", "title": [title], "type": "journal-article"},
        ]}})
        .to_string()
        .into_bytes(),
    );
    h.http
        .route(CROSSREF_TEN_RULES, 200, fixture("crossref_plos_pcbi.json"));
    let path = write_pdf(
        h._dir.path(),
        "mensh.pdf",
        &format!(
            "# {title}\n\nBrett Mensh, Konrad Kording\n\nGood scientific writing is essential.\n"
        ),
    );

    let imported = block_on(h.engine.import_pdf(path.to_str().unwrap())).unwrap();

    assert_eq!(imported.identification, Identification::TitleSearch);
    assert_eq!(
        imported.item.doi.as_deref(),
        Some("10.1371/journal.pcbi.1005619")
    );
    assert_eq!(imported.item.title, title);
}

/// A work as Crossref's `works/{doi}` answers it.
fn crossref_work(doi: &str, title: &str, authors: &[&str]) -> Vec<u8> {
    let authors: Vec<_> = authors
        .iter()
        .map(|family| serde_json::json!({"family": family, "given": "A."}))
        .collect();
    serde_json::json!({"message": {
        "DOI": doi, "title": [title], "type": "journal-article", "author": authors
    }})
    .to_string()
    .into_bytes()
}

/// What Crossref really answers for these two titles: another paper first.
#[test]
fn a_paper_with_a_similar_title_and_another_author_is_never_taken() {
    let h = harness();
    let search = |title: &str, hits: &[(&str, &str)]| {
        let items: Vec<_> = hits
            .iter()
            .map(|(doi, title)| {
                serde_json::json!({"DOI": doi, "title": [title], "type": "journal-article"})
            })
            .collect();
        h.http.route(
            &paper_fetch::title_search_url(title, None),
            200,
            serde_json::json!({"message": {"items": items}})
                .to_string()
                .into_bytes(),
        );
    };
    let work = |doi: &str, title: &str, authors: &[&str]| {
        h.http.route(
            &format!("https://api.crossref.org/works/{doi}"),
            200,
            crossref_work(doi, title, authors),
        );
    };

    // The same words in another order, and the paper itself is not listed.
    search(
        "Attention Is All You Need",
        &[("10.1007/978-3-031-84300-6_13", "Is Attention All You Need?")],
    );
    work(
        "10.1007/978-3-031-84300-6_13",
        "Is Attention All You Need?",
        &["Mineault"],
    );
    let path = write_pdf(
        h._dir.path(),
        "1706.03762.pdf",
        "# Attention Is All You Need\n\nAshish Vaswani, Noam Shazeer\n\nThe dominant models.\n",
    );
    let imported = block_on(h.engine.import_pdf(path.to_str().unwrap())).unwrap();
    assert_eq!(imported.identification, Identification::NotFound);
    assert_eq!(imported.item.doi, None);
    assert_eq!(imported.item.title, "Attention Is All You Need");

    // A survey of the paper comes before the paper. The PDF draws the accent
    // of the author's name as a character of its own.
    let title = "Deep Residual Learning for Image Recognition";
    let survey = format!("{title}: A Survey");
    search(
        title,
        &[
            ("10.3390/app12188972", &survey),
            ("10.1109/cvpr.2016.90", title),
        ],
    );
    work("10.3390/app12188972", &survey, &["Shafiq", "Gu"]);
    work("10.1109/cvpr.2016.90", title, &["Müller", "Zhang"]);
    let path = write_pdf(
        h._dir.path(),
        "1512.03385.pdf",
        &format!("# {title}\n\nKarl M¨uller, Xiangyu Zhang\n\nDeeper networks.\n"),
    );
    let imported = block_on(h.engine.import_pdf(path.to_str().unwrap())).unwrap();
    assert_eq!(imported.identification, Identification::TitleSearch);
    assert_eq!(imported.item.doi.as_deref(), Some("10.1109/cvpr.2016.90"));
}

#[test]
fn an_identifier_that_cannot_be_checked_stops_the_search_and_a_retry_finds_the_paper() {
    let h = harness();
    // The server is down for the paper's own DOI, and a search would find
    // another paper by the same author with nearly the same title.
    h.http.route(CROSSREF_DEEP_LEARNING, 503, Vec::new());
    let title = "Deep learning in neural networks";
    h.http.route(
        &paper_fetch::title_search_url(title, None),
        200,
        serde_json::json!({"message": {"items": [
            {"DOI": "10.1000/other", "title": [title], "type": "journal-article"},
        ]}})
        .to_string()
        .into_bytes(),
    );
    h.http.route(
        "https://api.crossref.org/works/10.1000/other",
        200,
        crossref_work("10.1000/other", title, &["LeCun"]),
    );
    let page = deep_learning_page(true).replace("# Deep learning\n", &format!("# {title}\n"));
    let path = write_pdf(h._dir.path(), "lecun2015.pdf", &page);

    let imported = block_on(h.engine.import_pdf(path.to_str().unwrap())).unwrap();
    assert!(matches!(
        imported.identification,
        Identification::Failed { .. }
    ));
    assert_eq!(imported.item.doi, None);
    assert_eq!(imported.item.lookup_status, LookupStatus::Failed);

    // Still down: the item keeps its PDF and can be tried again.
    let id = imported.item.id;
    assert!(matches!(
        block_on(h.engine.retry_lookup(&id)),
        Err(PaperError::Lookup { item_id, .. }) if item_id == id
    ));
    let row = h.engine.item_detail(&id).unwrap();
    assert_eq!(row.lookup_status, LookupStatus::Failed);
    assert_eq!(row.fields.title, title);

    h.http.route(
        CROSSREF_DEEP_LEARNING,
        200,
        fixture("crossref_nature14539.json"),
    );
    let row = block_on(h.engine.retry_lookup(&id)).unwrap();
    assert_eq!(row.id, id);
    assert_eq!(row.doi.as_deref(), Some("10.1038/nature14539"));
    assert_eq!(row.lookup_status, LookupStatus::Done);
    assert_eq!(h.engine.item_detail(&id).unwrap().attachments.len(), 1);
}

#[test]
fn the_model_reads_page_one_only_with_a_key_and_only_when_the_file_does_not_say() {
    let h = harness();
    let path = write_pdf(h._dir.path(), "lecun2015.pdf", &deep_learning_page(false));
    h.http.route(
        paper_fetch::MESSAGES_URL,
        200,
        model_answer("https://doi.org/10.1038/nature14539", "Deep learning"),
    );

    // Without a key nothing leaves the machine but Crossref requests, and the
    // file is kept under its own name for the user to identify.
    let unknown = block_on(h.engine.import_pdf(path.to_str().unwrap())).unwrap();
    assert_eq!(unknown.identification, Identification::NotFound);
    assert_eq!(unknown.item.title, "lecun2015");
    assert_eq!(unknown.item.lookup_status, LookupStatus::Failed);
    assert!(unknown.item.has_pdf);
    assert!(h.http.requests().iter().all(|r| r.method == "GET"));

    let mut settings = h.engine.settings();
    settings.anthropic_api_key = " sk-test ".into();
    h.engine.update_settings(settings).unwrap();
    // The file is in the library now, so importing it again shows that item.
    assert!(matches!(
        block_on(h.engine.import_pdf(path.to_str().unwrap())),
        Err(PaperError::Duplicate { item_id, .. }) if item_id == unknown.item.id
    ));
    h.engine
        .delete_items(std::slice::from_ref(&unknown.item.id))
        .unwrap();
    let found = block_on(h.engine.import_pdf(path.to_str().unwrap())).unwrap();
    assert_eq!(found.identification, Identification::Model);
    assert_eq!(found.item.doi.as_deref(), Some("10.1038/nature14539"));
    assert_eq!(found.item.title, "Deep learning");

    let posts: Vec<_> = h
        .http
        .requests()
        .into_iter()
        .filter(|r| r.method == "POST")
        .collect();
    assert_eq!(posts.len(), 1);
    assert_eq!(posts[0].headers["x-api-key"], "sk-test");
    let sent: serde_json::Value = serde_json::from_slice(&posts[0].body).unwrap();
    let image = sent["messages"][0]["content"][0]["source"]["data"]
        .as_str()
        .unwrap();
    assert!(image.starts_with("iVBORw0KGgo"), "page 1 goes as a PNG");

    // A DOI the model misreads is not trusted: its registered title differs.
    h.http.route(
        paper_fetch::MESSAGES_URL,
        200,
        model_answer("10.1371/journal.pcbi.1005619", "Deep learning"),
    );
    h.http
        .route(CROSSREF_TEN_RULES, 200, fixture("crossref_plos_pcbi.json"));
    h.engine
        .delete_items(std::slice::from_ref(&found.item.id))
        .unwrap();
    let other = write_pdf(h._dir.path(), "copy.pdf", &deep_learning_page(false));
    let misread = block_on(h.engine.import_pdf(other.to_str().unwrap())).unwrap();
    assert_eq!(misread.identification, Identification::NotFound);
    assert_eq!(misread.item.doi, None);
}

#[test]
fn a_rejected_key_is_reported_and_the_pdf_is_kept() {
    let h = harness();
    let mut settings = h.engine.settings();
    settings.anthropic_api_key = "sk-wrong".into();
    h.engine.update_settings(settings).unwrap();
    h.http.route(
        paper_fetch::MESSAGES_URL,
        401,
        b"{\"type\":\"error\"}".to_vec(),
    );
    let path = write_pdf(h._dir.path(), "lecun2015.pdf", &deep_learning_page(false));

    let imported = block_on(h.engine.import_pdf(path.to_str().unwrap())).unwrap();

    assert_eq!(
        imported.identification,
        Identification::Failed {
            message: "Anthropic did not accept the API key.".into()
        }
    );
    assert!(imported.item.has_pdf);
}

#[test]
fn importing_a_paper_already_in_the_library_gives_that_item_the_pdf() {
    let h = harness();
    let existing = block_on(h.engine.add_by_identifier("10.1038/nature14539")).unwrap();
    assert!(!existing.has_pdf);
    let path = write_pdf(h._dir.path(), "lecun2015.pdf", &deep_learning_page(true));

    let result = block_on(h.engine.import_pdf(path.to_str().unwrap()));

    assert_eq!(
        result.unwrap_err(),
        PaperError::Duplicate {
            doi: "10.1038/nature14539".into(),
            item_id: existing.id.clone()
        }
    );
    let rows = h.engine.list_items(&ItemQuery::default()).unwrap();
    assert_eq!(rows.len(), 1, "the new row is gone");
    assert!(rows[0].has_pdf);

    // A second copy changes nothing: the item keeps its first PDF.
    let again = block_on(h.engine.import_pdf(path.to_str().unwrap()));
    assert!(matches!(again, Err(PaperError::Duplicate { .. })));
    assert_eq!(
        h.engine
            .item_detail(&existing.id)
            .unwrap()
            .attachments
            .len(),
        1
    );
}

#[test]
fn offline_imports_keep_the_file_and_non_pdfs_add_nothing() {
    let h = harness();
    h.http.fail_with("no route to host");
    let path = write_pdf(h._dir.path(), "lecun2015.pdf", &deep_learning_page(true));
    let imported = block_on(h.engine.import_pdf(path.to_str().unwrap())).unwrap();
    assert_eq!(
        imported.identification,
        Identification::Failed {
            message: "no route to host".into()
        }
    );
    assert_eq!(imported.item.title, "lecun2015");
    assert!(imported.item.has_pdf);

    let html = h._dir.path().join("paper.pdf");
    std::fs::write(&html, "<html>Access denied</html>").unwrap();
    assert!(matches!(
        block_on(h.engine.import_pdf(html.to_str().unwrap())),
        Err(PaperError::NotPdf { .. })
    ));
    assert_eq!(h.engine.list_items(&ItemQuery::default()).unwrap().len(), 1);
}

#[test]
fn citation_keys_are_given_once_kept_and_used_by_every_export() {
    let h = harness();
    let key = |id: &str| h.engine.item_detail(id).unwrap().citation_key;
    let set_key = |id: &str, key: &str| {
        h.engine.update_metadata(
            id,
            &MetadataPatch {
                citation_key: Some(key.to_string()),
                ..MetadataPatch::default()
            },
        )
    };
    let deep = block_on(h.engine.add_by_identifier("10.1038/nature14539"))
        .unwrap()
        .id;
    assert_eq!(key(&deep).as_deref(), Some("lecun2015deep"));

    // Papers that would share a key get the next free letters, past z.
    let fields = ItemFields {
        title: "Deep learning, again".into(),
        creators: vec![Creator::person("Yann", "LeCun")],
        year: Some(2015),
        ..ItemFields::default()
    };
    let twins: Vec<String> = (0..27)
        .map(|_| h.engine.create_item(&fields).unwrap().id)
        .collect();
    assert_eq!(key(&twins[0]).as_deref(), Some("lecun2015deepa"));
    assert_eq!(key(&twins[25]).as_deref(), Some("lecun2015deepz"));
    assert_eq!(key(&twins[26]).as_deref(), Some("lecun2015deepaa"));

    // Edits leave the key alone; emptying it makes one from the edited metadata.
    h.engine
        .update_metadata(
            &deep,
            &MetadataPatch {
                title: Some("Learning deep networks".into()),
                ..MetadataPatch::default()
            },
        )
        .unwrap();
    assert_eq!(key(&deep).as_deref(), Some("lecun2015deep"));
    h.events.take();
    set_key(&deep, "").unwrap();
    assert_eq!(key(&deep).as_deref(), Some("lecun2015learning"));
    assert_eq!(h.events.take(), [Event::Items(vec![deep.clone()])]);

    // A key the user types must be free in any case and fit in \cite{}.
    assert!(matches!(
        set_key(&twins[0], "LeCun2015Learning"),
        Err(PaperError::Library { .. })
    ));
    assert!(matches!(
        set_key(&twins[0], "two words"),
        Err(PaperError::Library { .. })
    ));
    assert_eq!(key(&twins[0]).as_deref(), Some("lecun2015deepa"));
    set_key(&twins[0], " lecun:again ").unwrap();
    assert_eq!(key(&twins[0]).as_deref(), Some("lecun:again"));

    // A paper in the trash holds on to its key, so undo brings it back.
    h.engine.delete_items(std::slice::from_ref(&deep)).unwrap();
    assert!(set_key(&twins[1], "lecun2015learning").is_err());
    h.engine.undo_delete().unwrap();
    assert_eq!(key(&deep).as_deref(), Some("lecun2015learning"));

    // Entries come sorted by key, whatever order the ids are in.
    let bib = h.engine.bibtex(&[deep.clone(), twins[1].clone()]).unwrap();
    let starts: Vec<&str> = bib.lines().filter(|line| line.starts_with('@')).collect();
    assert_eq!(
        starts,
        ["@misc{lecun2015deepb,", "@article{lecun2015learning,"]
    );
    assert!(bib.contains("  title = {Learning deep networks},\n  journal = {Nature},\n"));

    let path = h._dir.path().join("refs.bib");
    let written = block_on(h.engine.export_bib(
        &[deep.clone(), twins[1].clone(), deep.clone()],
        path.to_str().unwrap(),
    ))
    .unwrap();
    assert_eq!(written, 2, "an id listed twice is one entry");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), bib);

    let apa = block_on(
        h.engine
            .citation(std::slice::from_ref(&deep), CitationStyle::Apa),
    )
    .unwrap();
    assert_eq!(
        apa.text,
        "LeCun, Y., Bengio, Y., & Hinton, G. (2015). Learning deep networks. Nature, 521(7553), 436–444. https://doi.org/10.1038/nature14539"
    );
}

/// Two pages with a link, in a list both pages share. The first is turned a
/// quarter clockwise and shows only a part of itself.
fn linked_pdf(path: &std::path::Path) {
    let mut pdf = Document::with_version("1.5");
    let pages = pdf.new_object_id();
    let link = pdf.add_object(dictionary! {
        "Type" => "Annot",
        "Subtype" => "Link",
        "Rect" => vec![10.into(), 10.into(), 50.into(), 20.into()],
    });
    let links = pdf.add_object(vec![Object::Reference(link)]);
    let kids: Vec<Object> = (0..2)
        .map(|_| {
            pdf.add_object(dictionary! { "Type" => "Page", "Parent" => pages, "Annots" => links })
                .into()
        })
        .collect();
    pdf.set_object(
        pages,
        dictionary! {
            "Type" => "Pages",
            "Kids" => kids,
            "Count" => 2,
            "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
        },
    );
    let catalog = pdf.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages });
    pdf.trailer.set("Root", catalog);
    let first = pdf.get_pages()[&1];
    let first = pdf.get_dictionary_mut(first).unwrap();
    first.set("Rotate", 90);
    first.set(
        "CropBox",
        vec![20.into(), 40.into(), 592.into(), 752.into()],
    );
    pdf.save(path).unwrap();
}

/// The annotations of a page (from 1), in order.
fn page_annotations(pdf: &Document, page: u32) -> Vec<Dictionary> {
    let page = pdf.get_dictionary(pdf.get_pages()[&page]).unwrap();
    let (_, list) = pdf.dereference(page.get(b"Annots").unwrap()).unwrap();
    let list = list.as_array().unwrap().iter();
    list.map(|entry| pdf.dereference(entry).unwrap().1.as_dict().unwrap().clone())
        .collect()
}

fn subtypes(annotations: &[Dictionary]) -> Vec<&str> {
    annotations
        .iter()
        .map(|entry| str::from_utf8(entry.get(b"Subtype").unwrap().as_name().unwrap()).unwrap())
        .collect()
}

fn floats(entry: &Dictionary, key: &[u8]) -> Vec<f32> {
    let values = entry.get(key).unwrap().as_array().unwrap().iter();
    values.map(|value| value.as_float().unwrap()).collect()
}

#[test]
fn an_exported_pdf_has_the_annotations_and_the_library_keeps_its_own() {
    let h = harness();
    let source = h._dir.path().join("Linked.pdf");
    linked_pdf(&source);
    let item = h
        .engine
        .create_item(&ItemFields {
            title: "Linked".to_string(),
            ..ItemFields::default()
        })
        .unwrap();
    let pdf = block_on(h.engine.attach_file(&item.id, source.to_str().unwrap())).unwrap();
    let library_file = h.engine.attachment_file(&pdf.id).unwrap().path;
    let original = std::fs::read(&library_file).unwrap();

    let line = |left: f64, right: f64, bottom: f64| {
        let at = |x, y| PagePoint { x, y };
        Quad {
            top_left: at(left, bottom + 12.),
            top_right: at(right, bottom + 12.),
            bottom_left: at(left, bottom),
            bottom_right: at(right, bottom),
        }
    };
    let highlight = NewAnnotation {
        attachment_id: pdf.id.clone(),
        kind: AnnotationKind::Highlight,
        page_index: 1,
        quads: vec![line(200., 500., 700.), line(100., 300., 690.)],
        rect: None,
        color: "#FF8000".to_string(),
        selected_text: None,
        comment: Some("See \u{a7}3 \u{2014} \u{3a3}(x)".to_string()),
        text_before: None,
        text_after: None,
    };
    let stored = h.engine.create_annotation(&highlight).unwrap();
    // The same text highlighted again looks like one highlight.
    h.engine
        .create_annotation(&NewAnnotation {
            comment: None,
            ..highlight.clone()
        })
        .unwrap();
    let note = NewAnnotation {
        kind: AnnotationKind::Note,
        quads: Vec::new(),
        rect: Some(PageRect {
            x0: 40.,
            y0: 600.,
            x1: 60.,
            y1: 620.,
        }),
        ..highlight.clone()
    };
    h.engine.create_annotation(&note).unwrap();
    h.engine
        .create_annotation(&NewAnnotation {
            page_index: 2,
            ..note.clone()
        })
        .unwrap();
    // On the page as it is shown, 712 points wide and 572 high.
    h.engine
        .create_annotation(&NewAnnotation {
            kind: AnnotationKind::Text,
            page_index: 0,
            rect: Some(PageRect {
                x0: 100.,
                y0: 480.,
                x1: 270.,
                y1: 520.,
            }),
            comment: Some("\u{1ea4}n ph\u{1ea9}m \u{3b1}".to_string()),
            ..note
        })
        .unwrap();

    let target = h._dir.path().join("Copy.pdf");
    let exported = block_on(h.engine.export_pdf(&pdf.id, target.to_str().unwrap())).unwrap();
    assert_eq!(
        exported,
        ExportedPdf {
            highlights: 1,
            notes: 1,
            text_boxes: 1,
            left_out: 1
        }
    );
    assert_eq!(std::fs::read(&library_file).unwrap(), original);

    let copy = Document::load(&target).unwrap();
    let text = |entry: &Dictionary, key: &[u8]| {
        lopdf::decode_text_string(entry.get(key).unwrap()).unwrap()
    };
    let turned = page_annotations(&copy, 1);
    assert_eq!(subtypes(&turned), ["Link", "FreeText"]);
    assert_eq!(floats(&turned[1], b"Rect"), [72., 140., 112., 310.]);
    assert_eq!(
        text(&turned[1], b"Contents"),
        "\u{1ea4}n ph\u{1ea9}m \u{3b1}"
    );
    assert!(!turned[1].has(b"C"), "a text box has no fill");
    let marks = page_annotations(&copy, 2);
    assert_eq!(
        subtypes(&marks),
        ["Link", "Highlight", "Popup", "Text", "Popup"]
    );
    let mark = &marks[1];
    assert_eq!(
        floats(mark, b"QuadPoints"),
        [
            200., 712., 500., 712., 200., 700., 500., 700., //
            100., 702., 300., 702., 100., 690., 300., 690.,
        ]
    );
    assert_eq!(floats(mark, b"Rect"), [100., 690., 500., 712.]);
    assert_eq!(floats(mark, b"C"), [1., 128. / 255., 0.]);
    assert_eq!(text(mark, b"Contents"), "See \u{a7}3 \u{2014} \u{3a3}(x)");
    assert_eq!(text(mark, b"NM"), stored.id);
    assert_eq!(floats(&marks[3], b"Rect"), [40., 600., 60., 620.]);

    // The save dialog can point at the library's file, or at the file it was
    // copied from, which a document follows.
    for own in [std::path::Path::new(&library_file), &source] {
        block_on(h.engine.export_pdf(&pdf.id, own.to_str().unwrap())).unwrap_err();
        assert_eq!(std::fs::read(own).unwrap(), original);
    }
}

fn tag_names(engine: &Engine, item_id: &str) -> Vec<String> {
    let detail = engine.item_detail(item_id).unwrap();
    detail.tags.into_iter().map(|tag| tag.name).collect()
}

fn jev_requests(http: &FakeHttp) -> Vec<serde_json::Value> {
    http.requests()
        .into_iter()
        .filter(|request| request.url == paper_fetch::SYSTEM_ONE_URL)
        .map(|request| serde_json::from_slice(&request.body).unwrap())
        .collect()
}

#[test]
fn every_library_starts_with_the_measured_topic_list() {
    let h = harness();
    let topics = h.engine.topics().unwrap();
    assert_eq!(topics.len(), 27);
    assert_eq!(topics[0].name, "Software engineering");
    assert!(
        topics
            .iter()
            .any(|topic| topic.name == "GNSS spoofing" && topic.description.contains("Not face"))
    );

    let mine = |name: &str| Topic {
        name: name.into(),
        description: format!("Papers about {name}."),
    };
    h.engine
        .set_topics(&[mine(" GNSS "), mine("Agent harness")])
        .unwrap();
    let names: Vec<String> = h
        .engine
        .topics()
        .unwrap()
        .into_iter()
        .map(|t| t.name)
        .collect();
    assert_eq!(
        names,
        ["GNSS", "Agent harness"],
        "trimmed, in the given order"
    );
    assert!(matches!(
        h.engine.set_topics(&[mine("UAVs"), mine("uavs")]),
        Err(PaperError::Library { .. })
    ));
    assert_eq!(
        h.engine.topics().unwrap().len(),
        2,
        "a refused list changes nothing"
    );
}

#[test]
fn jev_tags_a_new_paper_once_and_again_only_when_asked() {
    let h = harness();
    let mut settings = h.engine.settings();
    settings.jev_api_key = " ts-key ".into();
    h.engine.update_settings(settings).unwrap();
    let topic = |name: &str| Topic {
        name: name.into(),
        description: String::new(),
    };
    h.engine
        .set_topics(&[
            topic("Computer vision"),
            topic("GNSS spoofing"),
            topic("Deep learning"),
        ])
        .unwrap();
    h.http.route(
        &paper_fetch::openalex_work_url("10.1038/nature14539", None),
        200,
        serde_json::json!({
            "keywords": [{"display_name": "convolutional neural networks"}],
            "abstract_inverted_index": {"Deep": [0], "learning": [1]},
        })
        .to_string()
        .into_bytes(),
    );
    let answers = |vision: f64| {
        serde_json::json!({"answers": {
            "t0": {"type": "noul", "noul": vision},
            "t1": {"type": "noul", "noul": 0.01},
            "t2": {"type": "noul", "noul": 0.97},
        }})
        .to_string()
        .into_bytes()
    };
    h.http
        .route(paper_fetch::SYSTEM_ONE_URL, 200, answers(0.85));

    let row = block_on(h.engine.add_by_identifier("10.1038/nature14539")).unwrap();
    let added = Event::TopicsAdded(
        row.id.clone(),
        vec!["Deep learning".into(), "Computer vision".into()],
    );
    let events = wait_for(&h.events, &added);
    let tags_at = events.iter().position(|e| *e == Event::Tags);
    assert!(
        tags_at.is_some_and(|at| at < events.iter().position(|e| *e == added).unwrap()),
        "the tag list is fresh when the app hears which tags were added: {events:?}"
    );
    assert_eq!(
        tag_names(&h.engine, &row.id),
        ["Computer vision", "Deep learning"]
    );
    let sent = jev_requests(&h.http);
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["state"]["title"], "Deep learning");
    assert_eq!(sent[0]["state"]["venue"], "Nature");
    assert_eq!(
        sent[0]["state"]["keywords"],
        serde_json::json!(["convolutional neural networks"])
    );
    assert_eq!(
        sent[0]["state"]["abstract"], "Deep learning",
        "Crossref has no abstract for this paper, so OpenAlex's is read"
    );
    assert_eq!(
        h.http
            .requests()
            .iter()
            .find(|r| r.url == paper_fetch::SYSTEM_ONE_URL)
            .unwrap()
            .headers["Authorization"],
        "Bearer ts-key"
    );

    // The user takes one tag off; looking the paper up again does not bring it back.
    h.engine
        .set_tags(&row.id, &["Deep learning".into()])
        .unwrap();
    block_on(h.engine.retry_lookup(&row.id)).unwrap();
    assert_eq!(
        jev_requests(&h.http).len(),
        1,
        "a paper is tagged automatically once"
    );
    assert_eq!(tag_names(&h.engine, &row.id), ["Deep learning"]);

    // Asking explicitly runs Jev again and adds only what the paper lacks.
    h.events.take();
    let tagged = block_on(h.engine.tag_with_topics(std::slice::from_ref(&row.id))).unwrap();
    assert_eq!(
        tagged,
        [TopicTags {
            item_id: row.id.clone(),
            tags: vec!["Computer vision".into()]
        }]
    );
    assert!(
        !h.events
            .take()
            .iter()
            .any(|e| matches!(e, Event::TopicsAdded(..)))
    );
    h.http
        .route(paper_fetch::SYSTEM_ONE_URL, 200, answers(0.79));
    assert_eq!(
        block_on(h.engine.tag_with_topics(std::slice::from_ref(&row.id))).unwrap(),
        [],
        "nothing new above the threshold"
    );

    h.http
        .route(paper_fetch::SYSTEM_ONE_URL, 401, b"{}".to_vec());
    let refused = block_on(h.engine.tag_with_topics(std::slice::from_ref(&row.id))).unwrap_err();
    assert!(
        matches!(&refused, PaperError::Settings { message } if message.contains("Jev API key"))
    );

    let mut settings = h.engine.settings();
    settings.jev_api_key = String::new();
    h.engine.update_settings(settings).unwrap();
    assert!(matches!(
        block_on(h.engine.tag_with_topics(std::slice::from_ref(&row.id))),
        Err(PaperError::Settings { .. })
    ));
}

#[test]
fn without_a_jev_key_nothing_is_sent_to_typesafe() {
    let h = harness();
    block_on(h.engine.add_by_identifier("10.1038/nature14539")).unwrap();
    assert!(jev_requests(&h.http).is_empty());
    assert!(h.engine.tags().unwrap().is_empty());
}

/// What the MCP server relies on: it reads the library beside the app,
/// never writes, and knows which PDF the app shows only while the app runs.
#[test]
fn a_read_only_engine_reads_beside_the_app_and_sees_its_reader_tabs() {
    let dir = tempfile::tempdir().unwrap();
    let library = dir.path().join("Library");
    let app = Engine::create_library_with(
        &library,
        EngineOptions {
            settings_dir: Some(dir.path().join("settings")),
            http: Some(Arc::new(FakeHttp::new())),
            manual_pdf_search: true,
            ..EngineOptions::default()
        },
    )
    .unwrap();
    let row = app
        .create_item(&ItemFields {
            title: "Deep learning".into(),
            doi: Some("10.1038/nature14539".into()),
            creators: vec![Creator::person("Yann", "LeCun")],
            year: Some(2015),
            ..ItemFields::default()
        })
        .unwrap();
    let pdf = write_pdf(dir.path(), "deep.pdf", &deep_learning_page(true));
    let attached = block_on(app.attach_file(&row.id, pdf.to_str().unwrap())).unwrap();
    let key = app.item_detail(&row.id).unwrap().citation_key.unwrap();

    let reader_settings = dir.path().join("reader-settings");
    let reader = Engine::open_library_with(
        &library,
        EngineOptions {
            settings_dir: Some(reader_settings.clone()),
            read_only: true,
            ..EngineOptions::default()
        },
    )
    .unwrap();
    assert!(
        paper_engine::recent_libraries_in(&reader_settings).is_empty(),
        "reading a library does not make it recent"
    );

    // A paper by any name a model may have for it.
    for reference in [
        row.id.clone(),
        key.clone(),
        key.to_uppercase(),
        " https://doi.org/10.1038/NATURE14539 ".to_string(),
    ] {
        assert_eq!(
            reader.find_item(&reference).unwrap(),
            Some(row.id.clone()),
            "{reference}"
        );
    }
    assert_eq!(reader.find_item("deep learning").unwrap(), None);
    assert_eq!(reader.find_item("10.1038/nature99999").unwrap(), None);

    // Writes fail, and the app's later writes are read.
    assert!(reader.save_note(&row.id, "from the reader").is_err());
    app.save_note(&row.id, "Read section 3 again").unwrap();
    assert_eq!(
        reader.note(&row.id).unwrap().as_deref(),
        Some("Read section 3 again")
    );

    assert_eq!(
        reader.reader_tabs().unwrap(),
        Some(ReaderTabs::default()),
        "the app runs but has told no tabs"
    );
    let tabs = ReaderTabs {
        attachment_ids: vec![attached.id.clone()],
        front: Some(attached.id.clone()),
    };
    app.set_reader_tabs(tabs.clone()).unwrap();
    assert_eq!(reader.reader_tabs().unwrap(), Some(tabs.clone()));

    // Like an app that crashed: its tabs file stays, its lock goes.
    drop(app);
    assert_eq!(reader.reader_tabs().unwrap(), None);

    let app = Engine::open_library_with(
        &library,
        EngineOptions {
            settings_dir: Some(dir.path().join("settings")),
            ..EngineOptions::default()
        },
    )
    .unwrap();
    app.set_reader_tabs(tabs.clone()).unwrap();
    assert_eq!(reader.reader_tabs().unwrap(), Some(tabs));
    app.close();
    assert_eq!(reader.reader_tabs().unwrap(), None);
}

#[test]
fn pdf_text_comes_page_by_page_within_the_character_budget() {
    let h = harness();
    let row = h
        .engine
        .create_item(&ItemFields {
            title: "A long paper".into(),
            ..ItemFields::default()
        })
        .unwrap();
    let markdown: String = (1..=150)
        .map(|n| format!("Paragraph {n} is about residual learning.\n\n"))
        .collect();
    let pdf = write_pdf(h._dir.path(), "long.pdf", &markdown);
    let id = block_on(h.engine.attach_file(&row.id, pdf.to_str().unwrap()))
        .unwrap()
        .id;

    let all = block_on(h.engine.pdf_text(&id, 0, u32::MAX)).unwrap();
    assert!(all.page_count >= 3, "{} pages", all.page_count);
    assert_eq!(
        all.pages
            .iter()
            .map(|page| page.page_index)
            .collect::<Vec<_>>(),
        (0..all.page_count).collect::<Vec<_>>()
    );
    let text: String = all.pages.iter().map(|page| page.text.as_str()).collect();
    let mut from = 0;
    for n in 1..=150 {
        let at = text[from..]
            .find(&format!("Paragraph {n} is"))
            .unwrap_or_else(|| panic!("paragraph {n} missing or out of order"));
        from += at;
    }

    let chars = |index: usize| all.pages[index].text.chars().count() as u32;
    let first_two = chars(0) + chars(1);
    let two = block_on(h.engine.pdf_text(&id, 0, first_two)).unwrap();
    assert_eq!(two.pages, all.pages[..2]);
    let one = block_on(h.engine.pdf_text(&id, 0, first_two - 1)).unwrap();
    assert_eq!(one.pages, all.pages[..1]);
    let small = block_on(h.engine.pdf_text(&id, 1, 1)).unwrap();
    assert_eq!(
        small.pages,
        all.pages[1..2],
        "one page even when it is over the budget"
    );
    let past = block_on(h.engine.pdf_text(&id, all.page_count, 100)).unwrap();
    assert_eq!((past.page_count, past.pages.len()), (all.page_count, 0));
}

#[test]
fn reference_entries_get_printed_identifiers_and_searches_are_asked_once() {
    let h = harness();
    let markdown = format!(
        "{}\n## References\n\n\
         1. Hinton G, Osindero S. A fast learning algorithm for deep belief nets. Neural Comput. 2006. doi:10.1162/neco.2006.18.7.1527\n\
         2. Rumelhart D, Hinton G, Williams R. Learning representations by back-propagating errors. Nature. 1986.\n\
         3. Vaswani A, et al. Attention is all you need. arXiv:1706.03762\n",
        deep_learning_page(true)
            .split("## References")
            .next()
            .unwrap()
    );
    let path = write_pdf(h._dir.path(), "lecun2015.pdf", &markdown);
    let imported = block_on(h.engine.import_pdf(path.to_str().unwrap())).unwrap();
    let detail = h.engine.item_detail(&imported.item.id).unwrap();
    let attachment = detail.attachments[0].id.clone();

    let references = block_on(h.engine.references(&attachment, None))
        .unwrap()
        .expect("a references section");
    let found: Vec<_> = references
        .references
        .iter()
        .map(|r| {
            (
                r.number,
                r.doi.as_deref(),
                r.arxiv_id.as_deref(),
                r.found_by,
            )
        })
        .collect();
    assert_eq!(
        found,
        vec![
            (
                Some(1),
                Some("10.1162/neco.2006.18.7.1527"),
                None,
                ReferenceSource::Printed
            ),
            (Some(2), None, None, ReferenceSource::Unresolved),
            (Some(3), None, Some("1706.03762"), ReferenceSource::Printed),
        ]
    );
    assert!(references.references[0].parts[0].rect.x1 > references.references[0].parts[0].rect.x0);

    let unresolved = &references.references[1];
    let title = "Learning representations by back-propagating errors";
    h.http.route(
        &paper_fetch::title_search_url(&unresolved.text, None),
        200,
        serde_json::json!({"message": {"items": [
            {"DOI": "10.1038/323533A0", "title": [title], "type": "journal-article"},
        ]}})
        .to_string()
        .into_bytes(),
    );
    let searched = block_on(h.engine.search_reference(&attachment, 1, None)).unwrap();
    assert_eq!(searched.found_by, ReferenceSource::Search);
    assert_eq!(searched.doi.as_deref(), Some("10.1038/323533a0"));
    assert_eq!(searched.title.as_deref(), Some(title));

    // The answer is kept: neither reading again nor asking again searches.
    let searches = || {
        h.http
            .requests()
            .iter()
            .filter(|r| r.url.contains("query.bibliographic"))
            .count()
    };
    assert_eq!(searches(), 1);
    let again = block_on(h.engine.references(&attachment, None))
        .unwrap()
        .unwrap();
    assert_eq!(again.references[1].found_by, ReferenceSource::Search);
    block_on(h.engine.search_reference(&attachment, 1, None)).unwrap();
    assert_eq!(searches(), 1);
    assert!(matches!(
        block_on(h.engine.search_reference(&attachment, 9, None)),
        Err(PaperError::NotFound { .. })
    ));
}
