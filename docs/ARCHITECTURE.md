# Architecture

## Shape

Paper is a Rust engine with one Rust desktop app on top of it. The engine owns the library database, metadata lookup, PDF downloads, citations, and settings, and it exposes one API through `paper-engine`. The app is `paper-app`, built with GPUI through gpui-kit, and it runs on macOS, Windows, and Linux. It calls the engine in process as an ordinary Rust crate and reads PDFs with PDFium through `paper-pdf`. On macOS, PDFKit draws the page pixels, also through `paper-pdf`. Up to release 0.12.0, the macOS app was a Swift application on AppKit, SwiftUI, and PDFKit. Release 0.13.0 replaced it with `paper-app`. See `docs/TECH_STACK.md` for why.

## Repository layout

The repository is one Cargo workspace. Every crate builds and runs its tests with `cargo test --workspace` on macOS, Windows, and Linux. Only `paper-app` depends on a UI toolkit, and only `paper-pdf` loads PDFium.

```text
paper/
├── Cargo.toml                 the workspace for all crates
├── crates/
│   ├── paper-core/            domain types, SQLite storage, library service, settings
│   ├── paper-ids/             DOI and arXiv parsing and normalization
│   ├── paper-fetch/           Crossref, OpenAlex, Unpaywall, arXiv, PMC clients and the lookup pipeline
│   ├── paper-identify/        reads the first pages of a PDF (pdf_oxide) and ranks its DOI and arXiv candidates
│   ├── paper-cite/            citation keys, BibTeX, and CSL output (hayagriva)
│   ├── paper-engine/          the public API: Engine, commands, view models, observer, threads
│   ├── paper-pdf/             PDFium on one worker thread: pages, characters, outline, links; no UI code
│   ├── paper-app/             the desktop app in GPUI: library cards, reader, inspector, settings
│   └── paper-mcp/             MCP server over stdio that lets AI assistants read the library
├── packaging/
│   ├── fetch-pdfium.sh        downloads and checks the PDFium build that the app ships
│   ├── macos/                 package.sh and Info.plist: the Apple Silicon Paper.app, the dmg, and the Sparkle zip
│   ├── windows/               paper.rc: the icon in the exe
│   ├── linux/                 paper.desktop
│   ├── icons/                 the app icon for each system
│   └── smoke/                 the scripts and driver files that gpui-smoke.yml runs
├── scripts/                   create-signing-cert.sh
├── docs/
└── .github/workflows/         gpui-app.yml, release.yml, gpui-smoke.yml
```

Dependency direction is strictly (`paper-app`, `paper-mcp`) → `paper-engine` → (`paper-core`, `paper-ids`, `paper-fetch`, `paper-identify`, `paper-cite`), and `paper-core` depends on nothing else in the workspace. `paper-app` also depends on `paper-pdf`, which depends on no other workspace crate. `paper-identify` depends only on `paper-ids` and the pure Rust `pdf_oxide`, never touches the network, and runs the same on every platform; it is how the engine reads a PDF it is given, separate from the app's reader. `paper-fetch` returns plain data types defined in `paper-core`. The app never opens the database, calls the network, or reads API responses itself, with one exception: its updater (`paper-app/src/update.rs`) reads `latest.json` from GitHub releases and downloads the new package. It sends no crash reports.

```diagram
┌──────────────────────────────────────────────────────┐   ┌──────────────────┐
│ paper-app (GPUI)                                     │──▶│ paper-pdf        │
│  Workspace  Sidebar  Cards  Inspector  Reader        │   │ PDFium worker    │
└──────────────────────────┬───────────────────────────┘   └──────────────────┘
                           │ Rust calls, in process        ┌──────────────────┐
                           │                               │ paper-mcp        │
                           ▼                               │ (stdio, read     │
┌──────────────────────────────────────────────────────┐◀──│ only)            │
│ paper-engine                                         │   └──────────────────┘
│  Engine, commands, view models, EngineObserver, pool │
└───────┬──────────────────┬──────────────────┬────────┘
        ▼                  ▼                  ▼
┌──────────────┐  ┌──────────────┐  ┌────────────┐  ┌────────────────┐
│ paper-core   │  │ paper-fetch  │  │ paper-cite │  │ paper-identify │
│ Library,     │  │ Resolver     │  │ bibtex,    │  │ pdf_oxide,     │
│ SQLite, FTS  │  │ pipeline     │  │ csl        │  │ DOI candidates │
└──────────────┘  └──────────────┘  └────────────┘  └────────────────┘
                   paper-ids (shared types live in paper-core)
```

## Engine API

`paper-engine` exposes one `Engine` object per open library. Its surface is small and typed, so `paper-app` and `paper-mcp` call it directly as a Rust library.

| Group | Methods | Notes |
|---|---|---|
| Library | `open_library(path)`, `create_library(path)`, `recent_libraries()`, `close()` | `Engine` is created by `open_library`. |
| Items | `list_items(ItemQuery) -> Vec<ItemRow>`, `item_detail(id) -> ItemDetail`, `find_item(reference) -> Option<String>`, `add_by_identifier(text)`, `retry_lookup(id)`, `import_pdf(path)`, `update_metadata(id, MetadataPatch)`, `delete_items(ids)`, `undo_delete()` | `ItemQuery` is text, scope, sort column, and direction; the text runs through FTS5. `scope` is a collection, a tag, or one of the smart lists. `add_by_identifier` inserts a `Pending` placeholder row at once, then fills it in from the lookup; a failed lookup leaves the row `Failed` for `retry_lookup`. `import_pdf` does the same for a PDF file and returns `ImportedPdf` with how the paper was identified (see below); a file nothing identifies stays as an item with its PDF and a `Failed` row, and a paper already in the library gets the PDF and returns `Duplicate`. |
| Collections and tags | `collection_tree() -> Vec<CollectionNode>`, `create_collection`, `rename_collection`, `move_collection`, `add_to_collection`, `tags()`, `set_tags(id, names)`, `set_tag_color(id, color)`, `set_favorite(ids, favorite)` | A tag's color is `#RRGGBB`; the app picks it from its palette when the tag is new. |
| Topics | `topics() -> Vec<Topic>`, `set_topics(topics)`, `tag_with_topics(ids) -> Vec<TopicTags>` | The library's topic list (name and description), which automatic tags come from. With a Jev API key set, a finished lookup or an identified import asks Jev once per paper which topics it is about and adds up to three as ordinary tags (see Topic tags below). `tag_with_topics` asks again for the papers the user picks and returns the tags each one gained. |
| Attachments | `attachment_file(id) -> AttachmentFile` (absolute path, last page, last zoom), `set_reading_position(id, page, zoom)`, `attach_file(item_id, path)`, `find_pdf(item_id)`, `first_figure(id) -> Option<Figure>`, `pdf_text(id, first_page, max_chars) -> PdfText`, `set_reader_tabs(ReaderTabs)`, `reader_tabs() -> Option<ReaderTabs>` | `pdf_text` and the reader tabs serve the MCP server (see below). `first_figure` says where a PDF's first figure is, for the paper's preview picture: the drawings and images above the "Figure 1" caption in the first eight pages, or else the largest embedded image. The app renders that region with PDFium through `paper-pdf` and caches it under `cache/previews/`. A finished `add_by_identifier` starts `find_pdf` on its own, and the app follows it through `pdf_progress` and `pdf_step`. `find_pdf` returns the PDF the item already has without touching the network, fails with `PdfNotFound` when no source offers one, and allows one search per item at a time. Zoom 0 means fit width. |
| Annotations | `annotations(attachment_id) -> Vec<Annotation>`, `create_annotation(New)`, `update_annotation(id, Patch)`, `delete_annotation(id)`, `import_embedded(attachment_id, Vec<New>)`, `export_pdf(attachment_id, path) -> ExportedPdf` | Geometry is in PDF user space, see below. `export_pdf` writes a copy of the PDF with the annotations in it, see PDF reader. |
| Notes | `note(item_id)`, `save_note(item_id, markdown)` | Autosave calls `save_note` with a debounce in the app. |
| Citations | `bibtex(ids) -> String`, `citation(ids, CitationStyle) -> Citation`, `export_bib(ids, path) -> u32` | Entries come sorted by citation key, and an id listed twice is cited once. `citation` returns the style's reference list as plain text and as HTML with the style's italics, for a rich paste; `CitationStyle` is `Apa` for now. `export_bib` writes the `.bib` file on an engine thread and returns the entry count. See Citation keys below. |
| Settings | `settings()`, `update_settings(Patch)`, `pinned_tabs()`, `set_pinned_tabs(item_ids)`, `pinned_boxes(attachment_id)`, `set_pinned_boxes(attachment_id, boxes)` | Pinned tabs are kept per library path, in tab order, and the boxes pinned over a PDF per attachment, the front one last. Contact email, OpenAlex key, Anthropic key, Jev API key, window state, panel sizes. |
| Events | `set_observer(Arc<dyn EngineObserver>)` with `items_changed(ids)`, `collections_changed()`, `tags_changed()`, `lookup_progress(item_id, LookupStatus)`, `pdf_progress(item_id, PdfStatus)`, `pdf_step(item_id, PdfStep)` (the source being asked, or bytes downloaded of the total, at most every 50 ms), `topics_added(item_id, tags)` (tags Jev gave a paper that was just added) | A trait the app implements. An event caused by a synchronous call arrives on the caller's thread before that call returns; everything a lookup does after it leaves for the network (database writes and events) runs on an engine thread, so the app hops to the main thread asynchronously, never with a blocking dispatch. Errors are not events: every `async fn` returns its own `PaperError`, and lookup errors carry the id of the row they left behind. |

Rules for the API. Reads that the UI needs on every keystroke or scroll, such as `list_items`, are synchronous and return in a few milliseconds from the database. Anything that touches the network or takes more than a few milliseconds is an `async fn` whose work runs on the engine's thread pool, so the engine needs no async runtime. Records are plain data (`ItemRow`, `ItemDetail`, `CollectionNode`, `Annotation`, `AttachmentFile`), enums are closed sets (`ItemKind`, `AnnotationKind`, `LookupStatus`, `SortColumn`), errors are one `PaperError` enum with a variant per subsystem, and no method returns a handle that the caller must keep alive except `Engine` itself. The app subscribes once with `set_observer`, so nothing in the engine ever calls back into the UI toolkit.

## MCP server for AI assistants

`paper-mcp` is a command line program that Claude Code, Codex, Claude Desktop, or any other MCP client starts and talks to over stdio. It ships as `Paper.app/Contents/MacOS/paper-mcp`, and its tools only read: `current_paper`, `read_paper`, `get_annotations`, `search_papers`, `get_paper`, `list_collections`, `list_tags`, and `get_citations`. It is a separate process, so it works whether Paper runs or not, and the async runtime the MCP SDK (`rmcp`) needs stays out of the engine and the app.

It opens the library with `EngineOptions::read_only`: the connection is `query_only`, a library whose schema is not this build's is refused rather than migrated, and nothing is written to the settings or the citation keys. SQLite's WAL lets it read while the app writes. The library it reads is `--library`, else `$PAPER_LIBRARY`, else the one Paper opened last, which it follows when the user switches.

Two engine calls exist for it. `find_item` takes whatever name a model has for a paper: its id, citation key, DOI, or arXiv ID. `pdf_text` returns the PDF's text page by page within a character budget, so a model reads a long paper in parts (Claude Code warns at 10,000 tokens of tool output and cuts at 25,000).

"The paper I am reading" comes from the app. A writable engine holds an exclusive lock on `cache/app.lock` while the library is open, and the app calls `set_reader_tabs` whenever its tabs or the tab in front change; the engine writes them to `cache/reader.json`. `reader_tabs` in another process reads that file only while it cannot take the lock. The operating system drops a process's locks when it ends, so a file left by a crash, or by Paper on another machine that syncs the folder, is never taken as what the user reads now. While the library tab is in front, the reader tab that was in front last still counts as the paper being read. The page the user is on is the attachment's `last_page`, which the reader already saves.

## Citation keys

Every paper gets a citation key, such as `vaswani2017attention`: the first author's family name, the year, and the first title word that is not a stop word, folded to lowercase ASCII (`Müller` → `muller`). A missing part is left out, and a paper with nothing usable is `paper`. When another paper has the key in any case, the next free of `a` to `z`, `aa`, ... is appended (`lecun2015deep`, `lecun2015deepa`).

A key is given once, when the paper's metadata is in: at the end of a lookup or an import, when a paper is typed in, and for older libraries when the library opens. From then on it never changes by itself, so a `.bib` file and the documents that cite it stay in step when metadata is edited or looked up again. The user can type a key in the metadata editor (it must be free in any case, and may not contain whitespace or `,{}()"#%'=\~`), and clearing the field makes a new key from the metadata as it is then. A paper in the trash keeps its key, so undo brings it back unchanged. A paper whose lookup is still running is cited under the key it would get, without storing it. `paper-cite` makes the key and writes BibTeX and CSL output as pure functions; `paper-core` stores the key in `items.citation_key` and picks the free suffix.

## Identifying a PDF

`import_pdf` reads the first three pages with `paper-identify` and tries three steps, stopping at the first answer that Crossref confirms. The measurements behind the order are in `docs/research/pdf-identification.md`.

1. File text. DOIs and arXiv IDs from the Info dictionary, the XMP packet, `doi.org` links, and the text of the pages, ranked by where they appear and cut off at a references heading. The best four are looked up, and one counts when its registered title is on page 1. `Identification::FileText`. When none counts and one could not be checked now (no network, or a server that is busy or down), identification stops there with `Identification::Failed`: the file names its paper, and a search could only find another one.
2. Title search. The first run of lines in the largest font on page 1, searched with Crossref's bibliographic query. A result counts when its title matches and its first author is named on page 1, best title first (supplementary files and peer reviews that share the title are skipped). The title is not enough: Crossref answers "Attention Is All You Need" with "Is Attention All You Need?", by another author. `Identification::TitleSearch`; the app may ask the user to check these, because titles collide.
3. Model. Only when the user has set an Anthropic API key: page 1 is rendered to a PNG of at most 1568 px and sent to `claude-haiku-5-5`, which returns the printed DOI, arXiv ID, title, and first author as JSON. A DOI it reads counts when its registered title matches the title it reads; otherwise its title goes through step 2. `Identification::Model`.

`retry_lookup` on an item with a PDF and no identifier runs the same steps again on the library's copy.

Without a key the file never leaves the machine; Crossref only sees the identifiers and title taken from it. The search and model responses are kept in `source_records` (`crossref_search`, `anthropic`) next to the lookup's own records.

## Topic tags

A paper gets up to three tags from the library's topic list without the user typing them, so the TAGS group can filter by subject. The research behind the design is in `docs/research/topic-tags.md`.

When a lookup finishes or an import identifies its paper, and the user has set a Jev API key, a job on the engine's pool does three things. First, it reads the paper's OpenAlex work by DOI for its keywords and abstract. Second, it sends the title, venue, abstract (Crossref's, else OpenAlex's), and keywords to TypeSafe's Jev model with one yes or no question per topic, built from the topic's name and description, in a single request. Third, it adds the topics Jev answers yes to with a probability of at least 0.8, at most three and the most likely first, as ordinary tags, and sends `tags_changed` and then `topics_added` so the app can show a toast. Both responses are kept in `source_records` (`openalex`, `typesafe`).

A paper is tagged automatically once. The `typesafe` record marks it, so a later `retry_lookup` does not bring back a tag the user removed. `tag_with_topics` asks again on request and only adds tags. Without a key nothing leaves the machine for TypeSafe and no tags are added. A key TypeSafe refuses is a `Settings` error.

## Data on disk

On first launch, the app creates `Paper Library` in the user's Documents folder, or in the home folder when the system names no Documents folder. A folder is recognized as a library when it contains `library.db`. The app keeps a list of recent libraries in its settings and opens the last used one on start. A folder given on the command line or in `PAPER_LIBRARY` opens instead, and a folder that holds no library yet becomes a new one.

```text
<library>/
├── library.db          SQLite, WAL mode; the WAL is folded back into this file on close so a synced folder sees one file
├── files/
│   └── <item uuid>/
│       └── <sanitized title>.pdf
└── cache/              page thumbnails, figure previews, extracted text; safe to delete
```

Settings (recent libraries, window state, each library's pinned reader tabs, each PDF's pinned boxes, theme, contact email for API user agents, OpenAlex, Anthropic, and Jev keys) are stored separately in the platform config directory (`~/Library/Application Support/com.betty2310.paper` on macOS, `%APPDATA%\betty2310\paper\config` on Windows, `~/.config/paper` on Linux) as `settings.json`, so a library directory can be shared between machines without sharing machine settings. The macOS app is not sandboxed, so it keeps no security scoped bookmarks. `PAPER_SETTINGS_DIR` replaces the settings folder, so test runs leave the user's settings alone.

## Database schema

All primary keys are UUID v7 strings. Every table has `created_at` and `modified_at` as UTC RFC 3339 text and a `deleted_at` column for soft deletes. Both are there so a sync layer can be added later without a migration of user data.

```sql
CREATE TABLE items (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL,              -- journal_article | conference_paper | preprint | other
  doi TEXT,                        -- lowercase, no prefix; unique among live rows (partial index)
  arxiv_id TEXT,
  title TEXT NOT NULL,
  container_title TEXT,            -- journal or proceedings
  container_short TEXT,
  publisher TEXT,
  year INTEGER,
  published_date TEXT,             -- YYYY, YYYY-MM, or YYYY-MM-DD
  volume TEXT, issue TEXT, pages TEXT,
  abstract TEXT,
  url TEXT,
  issn TEXT,
  language TEXT,
  oa_status TEXT,                  -- gold | hybrid | green | bronze | closed | unknown
  cited_by_count INTEGER,
  citation_key TEXT UNIQUE,        -- unique without regard to case (migration 2)
  lookup_status TEXT NOT NULL,     -- pending | done | failed
  favorite INTEGER NOT NULL DEFAULT 0,  -- listed first in every view (migration 3)
  extra TEXT,                      -- JSON for fields with no column yet
  created_at TEXT NOT NULL, modified_at TEXT NOT NULL, deleted_at TEXT
);
CREATE UNIQUE INDEX items_live_doi ON items(doi) WHERE deleted_at IS NULL AND doi IS NOT NULL;

CREATE TABLE creators (
  id TEXT PRIMARY KEY,
  item_id TEXT NOT NULL REFERENCES items(id),
  role TEXT NOT NULL,              -- author | editor
  position INTEGER NOT NULL,
  family TEXT, given TEXT, literal TEXT, orcid TEXT
);

CREATE TABLE attachments (
  id TEXT PRIMARY KEY,
  item_id TEXT NOT NULL REFERENCES items(id),
  relative_path TEXT NOT NULL,     -- under files/
  mime TEXT NOT NULL,
  sha256 TEXT NOT NULL,
  byte_size INTEGER NOT NULL,
  source_url TEXT,
  page_count INTEGER,
  last_page INTEGER, last_zoom REAL,
  created_at TEXT NOT NULL, modified_at TEXT NOT NULL, deleted_at TEXT
);

CREATE TABLE collections (
  id TEXT PRIMARY KEY,
  parent_id TEXT REFERENCES collections(id),
  name TEXT NOT NULL,
  position INTEGER NOT NULL,
  created_at TEXT NOT NULL, modified_at TEXT NOT NULL, deleted_at TEXT
);
CREATE TABLE collection_items (
  collection_id TEXT NOT NULL REFERENCES collections(id),
  item_id TEXT NOT NULL REFERENCES items(id),
  added_at TEXT NOT NULL,
  PRIMARY KEY (collection_id, item_id)
);

CREATE TABLE tags (id TEXT PRIMARY KEY, name TEXT UNIQUE NOT NULL, color TEXT);
CREATE TABLE item_tags (item_id TEXT NOT NULL, tag_id TEXT NOT NULL, PRIMARY KEY (item_id, tag_id));

CREATE TABLE topics (              -- what automatic tags can be named (migration 4)
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL COLLATE NOCASE UNIQUE,
  description TEXT NOT NULL,       -- read by Jev; says what the topic covers and what it does not
  position INTEGER NOT NULL,
  created_at TEXT NOT NULL, modified_at TEXT NOT NULL
);

CREATE TABLE notes (
  id TEXT PRIMARY KEY,
  item_id TEXT NOT NULL REFERENCES items(id),
  markdown TEXT NOT NULL,
  created_at TEXT NOT NULL, modified_at TEXT NOT NULL, deleted_at TEXT
);

CREATE TABLE annotations (
  id TEXT PRIMARY KEY,
  attachment_id TEXT NOT NULL REFERENCES attachments(id),
  kind TEXT NOT NULL,              -- highlight | text | underline | strikeout | note | rectangle | ink
  page_index INTEGER NOT NULL,     -- 0 based
  quads TEXT,                      -- JSON [[x1,y1,x2,y2,x3,y3,x4,y4], ...] in PDF user space
  rect TEXT,                       -- JSON [x0,y0,x1,y1], union of quads or note anchor
  paths TEXT,                      -- JSON for ink
  color TEXT NOT NULL,             -- #RRGGBB
  opacity REAL NOT NULL DEFAULT 1.0,
  selected_text TEXT,              -- text under the quads
  comment TEXT,
  text_before TEXT, text_after TEXT,   -- 32 chars of context for re-anchoring after a file swap
  sort_key TEXT NOT NULL,          -- page index + top y, for ordered listing
  created_at TEXT NOT NULL, modified_at TEXT NOT NULL, deleted_at TEXT
);

CREATE TABLE source_records (      -- raw API responses, for re-mapping later
  item_id TEXT NOT NULL, source TEXT NOT NULL, fetched_at TEXT NOT NULL, json TEXT NOT NULL,
  PRIMARY KEY (item_id, source)
);

CREATE VIRTUAL TABLE items_fts USING fts5(   -- recreated in migration 5
  item_id UNINDEXED, title, authors, container_title, abstract, tags, note, annotation_text,
  tokenize = 'unicode61 remove_diacritics 2');
```

The `items_fts` table is a search index kept in sync by the library service after each write. It ignores accents: the tokenizer takes them off letters, and the library writes the Vietnamese "đ", which is not a "d" with an accent in Unicode, as "d" in the index and in what is searched for. Full text of PDFs is not indexed in the MVP but the extracted text can be cached under `cache/` for in-document search.

## Threading model

The engine owns its threads, and the app owns the GPUI main thread. Nothing in the engine knows which thread the app calls from, and nothing in the app touches engine internals.

1. Synchronous engine reads (`list_items`, `item_detail`, `annotations`, `collection_tree`) run on the caller's thread against a `Mutex<Connection>`. The app calls them from the GPUI main thread, so they must return in a few milliseconds, which the 5,000 item target in `docs/PRD.md` holds at. Writes are short transactions on the same connection.
2. Async engine work (lookups, downloads, imports, exports, Zotero import) runs on a small fixed thread pool inside the engine (`POOL_SIZE`, four threads). Each `async fn` returns a future that a pool thread completes, and the app awaits it in a GPUI task. HTTP uses the blocking `ureq` client on these threads. The resolver pipeline runs the lookups for one item sequentially and several items concurrently, with a per host rate limiter (Crossref 10 per second, arXiv one per three seconds, others 5 per second).
3. Events reach the app through `EngineObserver`: on the caller's thread for synchronous calls, on an engine thread for everything a lookup does once it has left for the network. The app never touches a view from the observer (see Events below). `close()` returns at once; a lookup still waiting on the network finishes on its thread without reaching the observer, and the database closes when the last reference goes away.
4. PDF work runs on one PDFium worker thread that `paper-pdf` starts at launch. PDFium is not thread safe, so this thread owns the PDFium library and every open document. A `Pdf` handle sends a request to the worker and blocks until the answer comes back, so the app calls it only from GPUI's background executor, never from the main thread. On macOS, `paper-pdf` also starts a PDFKit worker thread (`crates/paper-pdf/src/kit.rs`), which draws the page bitmaps. The PDFium worker draws them when PDFKit cannot open the document, when the document is locked, or when PDFKit gives a page another size.

```diagram
 GPUI main thread                    engine thread pool             PDFium worker
┌─────────────────────┐  sync call  ┌─────────────────────┐   ┌──────────────────┐
│ Workspace, Reader,  │────────────▶│ sqlite (mutex),     │   │ libpdfium and    │
│ views               │  async fn   │ ureq, pipeline      │   │ the open         │
│ event channel       │◀────────────│ EngineObserver      │   │ documents        │
└──────────┬──────────┘   channel   └─────────────────────┘   └────────▲─────────┘
           │ background executor: page, text, and outline requests     │
           └───────────────────────────────────────────────────────────┘
```

## Events

`paper-app` implements `EngineObserver` as `ChannelObserver` in `crates/paper-app/src/events.rs`. Each observer call only sends an `EngineEvent` (items, collections, tags, a lookup's status, a PDF search's status, or a PDF search's step) on an unbounded channel, so it is safe on any thread. The workspace runs one task on the main thread that waits for the first event, takes every other event already in the channel, reloads the rows, collections, and tags that changed, follows each lookup and PDF search in that paper's toast and in the inspector (`progress.rs`), and redraws the window once. The observer ignores the topic events for now.

## PDF reader

A reader tab (`crates/paper-app/src/reader.rs`) shows the pages of one PDF in a scrolling GPUI list. Opening works as follows. First, the app asks the engine for `attachment_file(id)`, which returns the absolute path inside the library folder, the last page, and the last zoom. Second, on the background executor it asks the engine for `annotations(attachment_id)` and asks the PDFium worker to open the file, which returns the size of each page and the outline. Third, on the main thread the list lays out every page at its size in points times the zoom, so the scroll bar is right before any page is drawn, and it scrolls to the last page. The zoom is fit width or a scale from 50% to 400%.

A page is drawn only when the list asks for it, which means it is on screen or next to it. The worker renders the page into a bitmap that maps one to one onto the screen's pixels, and the page shows white until the bitmap arrives. A page of more than 12 megapixels (`MAX_PIXELS`) gets a 6 megapixel bitmap that is stretched to the page. 100 ms after scroll and zoom stop (`SETTLE`), it also gets a bitmap of the part on screen at one pixel per device pixel, so memory follows the size of the window and not the zoom. At most two pages render at once (`MAX_RENDERING`), and pages more than two pages away from the screen give their bitmaps back to the GPU (`KEEP_AROUND`). The time to the first page bitmap is what the 300 ms target measures, and `--bench` reports it.

Selection comes from character boxes. After a page's bitmap arrives, the reader asks the worker for the page's text (`Pdf::text`), a `Layout` (`crates/paper-pdf/src/layout.rs`). PDFium gives the characters in the order the PDF draws them, each with its box in PDF user space, its font size, its baseline, and its angle, and it knows nothing of columns. The layout joins the characters into pieces of a line, the pieces into lines, and the lines into blocks that are read together: prose, code (letters of one width), a table (cells in rows and aligned columns), or text turned sideways. It holds the characters in reading order, with a line break after each line, and derefs to them, so `text.rs` works on it. `tex.rs` gives the symbols of TeX's math fonts their Unicode characters where the PDF has no mapping for them. The layout answers what the reader asks: the caret under the pointer (`caret_at`, which picks the block first, then the line, then the letter, and keeps a drag in its column), what two carets select (`select`, the cells of a column in a table), one rectangle per selected line (`rects`), and the text as a person would type it (`text`). A hyphen at a line end stays when the document's own words say so: `count` gives how often a word, a pair such as "high-level", or one half of a pair stands on a page. `text.rs` still turns a double click into a word, groups a highlight's characters into one rectangle per line (`line_rects`), and finds a search's matches. All of it is pure geometry, so the tests need no PDFium. The ideas are TextGlide's, which does the same for PDF.js; none of its code is in Paper. `reader/select.rs` holds the selection as two carets, each a page and a place in that page's layout, so it runs over pages: the drag that scrolls the view at its edges, Shift and a click, Select All, and the copy, which reads the text of pages not yet on screen first. Copy as LaTeX asks the layout for the selected formula's source (`Layout::latex`, in `formula.rs`). PDFium also gives each character's font and the box of its ink, and the thin horizontal lines drawn on the page, which are the bars of fractions and the roofs of roots. From these the module reads what is raised and lowered, what stands over and under a bar or under a sum, and which characters are Greek letters, script capitals, or operators, and writes the LaTeX for it. The numerator of a fraction and the limits of a sum are lines of their own in the layout, so the formula takes what its structure ties to the selection from the characters around it, and a formula on lines of its own is all that is printed on those lines but the equation's number. It answers `None` when a glyph has no name, a bracket does not close, or the rows have no brackets around them, and the reader then copies the text. It reads the page only, so it does not know the authors' macros or spacing.

Highlights are engine annotations. The floating bar over a selection, or ⇧⌘H, calls `create_annotation` with one quad per line, the selected text, and 32 characters of page text before and after it. The five colors are in `crates/paper-app/src/markup.rs`. A click on a highlight shows the bar again, which recolors it with `update_annotation` or removes it with `delete_annotation`. A color on a selection never adds a second layer over the highlights the selection touches (`markup::highlights_on`). When one highlight has all of the selection, it is recolored. Otherwise the selection grows over the highlights it touches (`markup::grow`), one new annotation takes that text and their comments, and the old ones are deleted. The bar over a selection also removes the highlights it touches. Paper 0.28.1 and older stored a second annotation over the first, and the two look like one, so a click picks every highlight under it in the newest one's color (`markup::highlights_at`), and the bar acts on all of them. Each page paints in four layers: the white page, then the marks (highlights, search matches, links, and printed identifiers), then the bitmap, then the selection. The bitmap is transparent where the page has no ink, so the marks sit under the text and the text stays black. A PDF that fills its page or a block, as slides and Typst's `page(fill: ..)` do, makes PDFium's bitmap opaque there, so `clear_white` in `reader.rs` turns the white part of every pixel into transparency: the page looks the same on white, and a mark under it shows as if multiplied with it. Under a dark or strongly colored fill a mark would still not show, so `is_covered` looks at the bitmap just above and below each mark's line, and such a mark is painted over the bitmap, translucent. The selection is always a translucent tint over the bitmap.

A highlight is drawn as felt tip strokes, one per line (`markup::stroke`): GPUI paths with wavering edges, slanted ends, darker ink at both ends, and dry streaks at the right. The shape comes from random numbers seeded with the highlight's id and the line's index, and scales with the line's height, so it stays the same as the page scrolls and zooms. Only the look is random: the library stores the plain quads.

Text boxes (`reader/text_boxes.rs`) are annotations of the kind `text`: `rect` is the box, `comment` the text, and `color` the text's color. The reader draws them over the bitmap in sizes given in points, so they zoom with the page. The width is the user's; the height comes from the text as it was last drawn, and is stored with it. While a box is edited it holds a `TextareaState`, and each change goes to the annotation in memory at once and to the library after a pause. `finish_text` saves what is left; it runs when the box closes, and before a reader goes away: with its tab, at quit, or when a new revision or a second pane takes over. A new box has no row until it has text.

A box the user pins over the pages (`reader/pins.rs`) is a rectangle of a page in PDF user space and the place and width of its panel. The panel draws that part of the page with `render_region` for its own size and zoom, one bitmap pixel per device pixel, 100 ms after a resize or a zoom stops, and puts the page's highlights and search matches under or over the ink as the page does. `is_covered` looks at the panel's own bitmap for this, because the page's is gone once the page is far away. A draft that compiles again draws its pins again from the new revision.

The library file is never written. Highlights and text boxes live only in the `annotations` table, and PDFium opens the file only to read it. Underline, strikeout, sticky notes, rectangles, in-document search, links, and the import of embedded annotations are not in the app yet.

`Engine::export_pdf` writes a copy of the PDF with its highlights, notes, and text boxes as standard PDF annotations, so other apps can select, edit, and remove them (`crates/paper-engine/src/export.rs`). The copy is the library's file byte for byte, followed by an incremental update that `lopdf` writes: the new annotations and the pages that list them. A highlight becomes a `Highlight` annotation with the stored quads, a note a `Text` annotation, and a comment the annotation's `Contents` with a `Popup`. A text box becomes a `FreeText` annotation. Each has its own appearance stream, because some viewers draw nothing without one; a highlight is flat color multiplied with the page, not the felt tip stroke. A text box is drawn in Mansalva, the reader's font for it (`paper_core::text_box`), and the copy holds the characters it uses. Symbols that Mansalva does not have, such as ∈ and ∇, are in DejaVu Sans, which `pdf_oxide` bundles. Neither has Chinese, Japanese, or Korean, so these characters show as empty boxes until another app edits the text, which `Contents` holds in full. The reader stores a text box where the page shows it, so `as_shown` turns its place into user space on a page with a `Rotate` or a `CropBox`. An encrypted PDF that opens without a password stays encrypted. A new `AnnotationKind` needs its own arm in `add_to_page`, which returns its entries and its appearance. The export refuses to write into the library's files or over the file the PDF was copied from.

Coordinates in the database are PDF user space (points, origin bottom left, unrotated, inside the crop box). `paper-pdf` returns every page size, character box, and link in that space, and the reader converts points to pixels only when it paints. A stored quad keeps its corners in the order of a PDF `QuadPoints` array, the same order the Swift app of 0.12.0 and older wrote, so highlights made in that app show in the same place.

The sidebar of a reader tab lists the outline, and a click on an entry scrolls to its page. The workspace saves the current page and zoom with `set_reading_position` when a reader tab leaves the front, when it closes, and when the app quits. It also calls `set_reader_tabs` whenever the tabs or the tab in front change, for the MCP server. The research behind the PDFium reader is in `docs/research/pdf-engines.md`.

A reader tab holds one or two `Reader`s (`workspace/panes.rs`), which pane is in use, and the left pane's share of the width. `front_reader` returns the pane in use, and everything that acts on the front PDF goes through it. Before each frame the workspace gives each reader its `Pane`: its width, whether the tab is split, and whether the pane is in use. `sync_pane_focus` keeps the keyboard and the pane in use together. Two readers of one PDF share the document PDFium holds open through an `OpenDocument`, which closes it with the last reader. A reader tells the workspace about a changed highlight, or a link to open beside, with a `ReaderEvent`. For the MCP server, a split counts as its PDFs, and the pane in use is the one in front.

## Lookup pipeline

```text
input ──▶ normalize (paper-ids) ──▶ Crossref /works/{doi}
                                    │ 404
                                    ▼
                                  /works/{doi}/agency ──▶ doi.org content negotiation (CSL JSON)
                                    │
                                    ▼
                                  item saved, UI updated
                                    │
                                    ▼ (background)
                                  OpenAlex work by DOI ──▶ oa status, pdf_url, topics, pmcid
                                    │
                                    ▼
                                  PDF candidates in order:
                                    arXiv ▶ OpenAlex best_oa_location ▶ Unpaywall ▶ Europe PMC ▶ landing page meta tag
                                    │
                                    ▼
                                  download, verify %PDF, sha256, store, attach
```

Each stage writes its raw response to `source_records` and emits a `LookupEvent` so the UI can show progress per item.

## Application structure

`crates/paper-app/src/main.rs` opens the library with `Engine::open_library_with` or `Engine::create_library_with`, starts the PDFium worker, and then starts GPUI. It looks for PDFium in `PAPER_PDFIUM_DIR`, next to the executable, in `../lib/paper` (the Linux package), and in `../Frameworks` (the macOS app bundle), in that order. Without PDFium the library still works, and a reader tab says that PDFium is missing. The app holds the `Engine` in an `Arc` and gives clones to the workspace, the previews, the reader tabs, and the Settings window.

The library opens in one window with a transparent title bar, 44 px high, that holds the list title and the tabs. On macOS the traffic lights sit in this bar and the window background is blurred. `Workspace` (`workspace.rs`) owns the window's content in three panes. The sidebar lists the smart lists, the collections, and the tags, or the outline in a reader tab. The center shows the library as paper cards in justified rows (`cards/`), or the reader tab in front, with one PDF or two side by side. The inspector (`inspector.rs`) shows everything about the selected paper. `previews.rs` makes each card's picture from the paper's first figure, or from the top of its first page, and caches it under `cache/previews/`. A PDF dropped on the window, or picked with File > Import PDFs…, goes to `import_pdf` on the background executor; a PDF dropped on a paper without one, or picked with Attach PDF…, goes to `attach_file`. File > New Document… adds a PDF with a name the user gives with `create_item`, as a `Document` item, which is never looked up. File > Open…, a PDF dropped on a PDF tab, and each PDF the system opens the app with go to `open_pdf`: it opens the paper that has the same file (by SHA-256), or adds the file as a document named after its metadata title or file name, offline. `open_files.rs` turns macOS's open URLs (GPUI's `on_open_urls`) and command line paths into one channel that the workspace reads, and writes the Windows "Open with" keys; `Info.plist` and `paper.desktop` declare PDFs. A paper whose lookup failed offers Retry Lookup (`retry_lookup`), and one Paper could not identify offers Add DOI…, which writes the DOI with `update_metadata` and then looks the paper up again. The Settings window (`settings.rs`) opens at most once and saves each change at once through `update_settings` and `set_topics`.

User commands are GPUI actions declared once in `main.rs` (`OpenSelected`, `OpenBeside`, `SplitRight`, `SwitchPane`, `CloseTab`, `Find`, `NextTab`, `PreviousTab`, `ZoomIn`, `ZoomOut`, `FitWidth`, `CopySelection`, `CopyAsLatex`, `HighlightSelection`, `OpenSettings`, `Quit`). The key bindings use ⌘ on macOS and Ctrl on Windows and Linux. The app menu sends the same actions, and on macOS GPUI shows it in the system menu bar. The menu, the keys, and the buttons therefore share one code path per command.

Error handling follows one rule. Engine crates return `Result<T, PaperError>` with `thiserror` variants per subsystem, and `paper-engine` returns the one `PaperError` enum to the app. The app shows the errors of adding a paper, attaching a PDF, and looking a paper up in that paper's toast, and writes other errors to standard error with a `paper-app:` prefix. A failed lookup leaves the item `Failed`, and `retry_lookup` runs it again.

## Testing

`paper-core` tests run against an in-memory SQLite database. `paper-ids` has table driven tests for DOI and arXiv forms. `paper-fetch` tests parse recorded JSON fixtures from each API and never hit the network. `paper-engine` tests exercise the public API end to end on a temporary library folder with a fake HTTP layer, and they are the contract that `paper-app` and `paper-mcp` rely on. `paper-pdf` tests the selection geometry in `text.rs` and the lines, blocks, carets, and copies of `layout.rs` on pages built in the tests, without PDFium, and `tests/generated_pdf.rs` reads a PDF built in the test through the real PDFium library when `PAPER_PDFIUM_DIR` names its folder. `paper-app` has unit tests for the justified card rows, the page bitmap sizes, and the key bindings. `cargo test --workspace` runs all of them, and `gpui-app.yml` runs it on macOS, Windows, and Linux with PDFium in place, after it builds each package.

`gpui-smoke.yml` tests the packages that ship, and someone runs it by hand. It uses the scripts in `packaging/smoke/` and runs on Linux and Windows. First, it seeds a library with 40 papers and three arXiv PDFs. Second, it launches the package (on Linux in a clean Ubuntu container), takes a screenshot, and checks that PDFium drew the card previews. Third, it runs a debug build with gpui-kit's driver, which opens the reader, selects text, makes a highlight, scrolls, quits, and opens the app again. The run then checks that the library stored the highlight and the page, and that the PDF's SHA-256 did not change. The `bench` feature adds `--bench`, which measures the startup time, the frame work while the library and the reader scroll, the time to the first page, and the memory with three tabs open.
