# Technology decisions

Each decision lists what we chose, why, and what we rejected. The detailed research behind these choices is in `docs/research/`. Dates and versions are as of 2026-10-28, except sections 1 to 4 and 10 to 12, which describe release 0.13.0 as of 2026-12-15.

## 1. Shape: a Rust engine and one GPUI app for macOS, Windows, and Linux

Decision: all logic lives in Rust crates that know nothing about any UI toolkit, exposed through one `paper-engine` crate. One desktop app, `paper-app`, is written in Rust with GPUI, calls the engine in process, and runs on macOS, Windows, and Linux. Release 0.13.0 is the first release of this app.

Why: one Rust codebase ships the same app on all three systems, and the engine split keeps view models, search, metadata, storage, and citations out of the UI code.

History: on 2026-10-28 this section chose a native UI per platform, macOS first, and the Swift app on AppKit, SwiftUI, and PDFKit shipped up to release 0.12.0. That decision rejected GPUI because it came only as weekly snapshot crates, and for the other reasons in `docs/research/gpui.md` and `docs/research/native-ui-rust-core.md`. The release of gpui 0.3.0 (2026-12-09) and gpui-kit 1.0 (2026-12-14) changed that decision.

Rejected: the Swift app on AppKit, SwiftUI, and PDFKit (it ran only on macOS, and Windows and Linux would each need another app). A browser app (the built in PDF viewer has no API, and publisher PDF hosts do not send CORS headers, so downloads need a server). Tauri (one web UI in the system webview, but the author wants native controls). Out of process IPC between engine and UI (crash isolation is not needed for publisher PDFs, and it would cost a shared memory path per platform).

## 2. UI toolkit: GPUI through gpui-kit, with gpui-component

Decision: `paper-app` depends on `gpui-kit = "=1.0.0"`, one crate that brings the official `gpui` 0.3.0, gpui-base, and gpui-component. Paper's own views (the title bar with tabs, the sidebar, the justified card rows, the reader, the inspector) are GPUI elements. gpui-component supplies the buttons, text inputs, selects, scroll bars, title bar, and theme. On macOS the app reads the system accent color and Light or Dark Mode through `objc2-app-kit`, and GPUI shows the app menu in the system menu bar.

Why: GPUI draws the same UI with the GPU on macOS, Windows, and Linux, and gpui-kit 1.0 pins the crates to one released version.

Rejected: the Swift app on AppKit and SwiftUI that shipped up to 0.12.0 (it ran only on macOS). Snapshot crates such as `gpui-pre` (they change every week, which was the reason GPUI was rejected on 2026-10-28). A native toolkit per platform (WinUI 3 and GTK 4 would each be another app to write and keep in step).

## 3. Engine calls: in process Rust, no bridge

Decision: `paper-app` and `paper-mcp` depend on `paper-engine` as an ordinary Rust crate and call its API directly. There is no FFI layer and no generated code. The app implements the `EngineObserver` trait in Rust (`crates/paper-app/src/events.rs`).

Why: the app is written in Rust, so it calls the engine with Rust types and needs no bindings.

Rejected: UniFFI with a `paper-ffi` crate and generated Swift bindings in an XCFramework (the Swift app needed it, and it was deleted with that app). Out of process IPC (see section 1).

## 4. PDF engine: PDFium through paper-pdf

Decision: the app renders pages, reads character boxes, the outline, and links with PDFium build chromium/8179 from bblanchon/pdfium-binaries, through `pdfium-render` 0.9.7 in the `paper-pdf` crate. PDFium is a shared library that the app loads at runtime from `PAPER_PDFIUM_DIR`, next to the executable, `../lib/paper`, or `../Frameworks`. PDFium is not thread safe, so one worker thread owns it and every open document, and other threads send it requests through a `Pdf` handle. `packaging/fetch-pdfium.sh` downloads the build and checks its SHA-256 for each system.

Why: PDFium renders nearly everything Chrome does and gives character boxes for selection on all three systems, under a permissive license.

Known costs: the app ships a PDFium library for each system, and every PDFium call waits its turn on the one worker thread. The reader draws highlights itself, under a page bitmap that PDFium renders transparent where the page has no ink.

On macOS, PDFKit draws the page pixels from release 0.24.0 (`crates/paper-pdf/src/kit.rs`). PDFium puts 13% to 17% less ink on the same glyphs than Core Graphics, so text looked lighter and less sharp than in Preview. PDFium still reads the page sizes, the character boxes, the outline, and the links on all three systems, and it draws a document that PDFKit cannot open.

Rejected: PDFKit as the only engine (it runs only on macOS). hayro (it renders pages but gives no text, search, link, or annotation API, so it cannot select text; see `docs/research/pdf-engines.md`). gpui-pdf (a GPUI viewer built on hayro, so it has the same limits). MuPDF (AGPL). poppler (GPL).

## 5. Annotation storage: database rows, PDF file untouched

Decision: unchanged from the original plan. Annotations live in SQLite keyed by attachment and page with quads in PDF user space (points, origin bottom left, unrotated). The app paints them itself, under the PDFium page bitmap. In 0.13.0 the app makes highlights only. `Engine::export_pdf` writes them as real PDF annotations into a copy, with `lopdf` 0.48: it appends to the file without rewriting the rest, also in an encrypted PDF, and can write any annotation with its own appearance. The import of embedded annotations is still planned.

Why: Zotero, Skim, sioyek, and ReadCube converged on this model. It keeps the user's file untouched, makes undo and library wide annotation search simple, and keeps the schema engine agnostic. For example, the Swift app fed the table through PDFKit up to 0.12.0, and the Rust app reads the same rows through PDFium.

## 6. Database: SQLite via rusqlite

Decision: `rusqlite` with the `bundled` feature and FTS5. Numbered SQL migrations applied at startup. The engine owns one connection behind a mutex and runs queries on its own thread pool.

Why: single file, zero setup, fast enough for tens of thousands of items, and the file is the user's data. Synchronous rusqlite fits an engine that owns plain threads.

Rejected: sqlx (async, needs tokio). sled or redb (no SQL, no FTS). GRDB in the Swift app (it would have split the data layer between two languages).

## 7. HTTP: ureq with rustls

Decision: `ureq 3` (blocking) with `rustls` and the platform certificate verifier, run on the engine's thread pool. User agent `Paper/<version> (<repo url>; mailto:<contact>)`.

Why: one metadata call and one PDF per added paper is a small volume, and a blocking client on a worker thread is the simplest correct option. The platform verifier checks certificates with the operating system's trust store, so certificates that a company or campus installs work. The engine stays free of an async runtime, so the app awaits its futures in GPUI tasks and needs no second runtime.

Rejected: reqwest and tokio (a runtime inside the engine is more moving parts than the workload needs). `URLSession` in the Swift app (it would have moved the lookup pipeline and polite usage rules out of the shared engine).

## 8. Metadata and PDF sources

Decision: unchanged. Crossref REST (polite pool) is the primary metadata source. DOI content negotiation (CSL JSON) is the fallback for DataCite DOIs. OpenAlex supplies open access status and PDF links, with Unpaywall second. arXiv and Europe PMC handle preprints and life science papers. Semantic Scholar is off by default. The app never scrapes aggressively and never bypasses paywalls. See `docs/research/doi-and-pdf-sources.md`.

## 9. Citations: hayagriva, and BibTeX written by hand

Decision: `hayagriva` for formatted citations (about 100 bundled CSL styles including APA), and a small BibTeX writer of our own in `paper-cite`, both in the engine. The writer keeps the escaping of LaTeX's special characters, the braces that protect capitals in titles, and the field order under our control and stable. `deunicode` folds names to ASCII for citation keys.

Rejected: `citeproc-rs` (abandoned). `biblatex` for writing (its output is fine, but we would still map every field and fix the escaping ourselves; it returns when Paper needs to read `.bib` files). Calling doi.org for BibTeX (local generation is instant and works offline).

## 10. Other choices

| Need | Engine (Rust) | App (Rust, GPUI) |
|---|---|---|
| Errors | `thiserror` per subsystem, one `PaperError` enum from `paper-engine` | written to standard error with a `paper-app:` prefix; no toasts yet |
| Logging | `tracing` events | `eprintln!` to standard error |
| Serialization | `serde`, `serde_json` for raw API responses and settings | not needed, the app uses the engine's Rust types |
| IDs | `uuid` v7 | opaque strings |
| Time | `jiff`, UTC RFC 3339 strings in SQLite | `SystemTime` in the engine's records |
| Paths | `directories` for the settings location | `directories` for the first library in Documents |
| Markdown preview | `pulldown-cmark` to HTML if needed later | none yet, the app has no note editor |
| Clipboard | none | GPUI's clipboard |
| File dialogs | none | none yet; PDFs are added by dropping them on the window |
| Updates | none | none |
| Crash reports | none | none |
| Fonts | none | the system fonts: New York on macOS, Georgia on Windows, and DejaVu Serif on Linux for titles, and the system interface font for the rest; Settings can pick other installed fonts |

## 11. Toolchain and build

Rust stable, edition 2024. The release profile uses `lto = "thin"`, `codegen-units = 1`, and `strip = true`, and build scripts and proc macros are not stripped, because stripping them breaks `dlopen` with Xcode 27. gpui-kit turns on runtime shaders, so a Mac without full Xcode can build the app. On Linux, GPUI needs the development packages for xkbcommon, Wayland, X11 xcb, Vulkan, and fontconfig, and clang. The macOS build sets `MACOSX_DEPLOYMENT_TARGET=11.0`.

Layout: one Cargo workspace at the repository root holds the engine crates, `paper-pdf`, `paper-app`, and `paper-mcp`. `packaging/` holds the scripts and files that turn the release builds into a package for each system, and `packaging/smoke/` holds the smoke test scripts.

CI: GitHub Actions. `gpui-app.yml` runs on every push to a branch that changes the crates, the packaging, or the Cargo files. On Linux (ubuntu-22.04) it runs `cargo fmt --check` and `cargo clippy` with warnings as errors, and on all three systems it builds the release app, makes the package, and runs `cargo test --workspace` with PDFium in place. `release.yml` runs on a tag `vX.Y.Z`, checks that the tag matches the version in `Cargo.toml`, calls `gpui-app.yml` with `release: true`, and publishes the packages as a GitHub release. `gpui-smoke.yml` runs by hand and tests the packages on Linux and Windows (see `docs/ARCHITECTURE.md`, Testing).

Packaging: the bundle identifier stays `com.betty2310.paper`, so the Rust app keeps the Swift app's library, settings, and privacy grants. `packaging/macos/package.sh` makes `Paper.app` for Apple silicon only, with `libpdfium.dylib` in `Contents/Frameworks` and `paper-mcp` next to the app's executable. It signs the app with a self-signed certificate (or ad hoc), without a Developer ID, and the app is not notarized or sandboxed. It writes a dmg, and with the Sparkle keys it also writes a signed zip and `appcast.xml`, only so that installs of the Swift app 0.12.0 and older can update once to the Rust app. The appcast requires Apple silicon, so the Swift app on an Intel Mac does not offer the update. The Windows package is a zip with `paper.exe`, `pdfium.dll`, and the licenses, and `crates/paper-app/build.rs` puts the icon into the exe. The Linux package is a tar.gz with `bin/paper`, `lib/paper/libpdfium.so`, `paper.desktop`, and the icon, in folders that match `~/.local` and `/usr/local`.

## 12. Platforms

Release 0.13.0 runs on macOS 11 and later (universal), on Windows x86_64, and on Linux x86_64 with glibc 2.35 or later (Ubuntu 22.04, Debian 12, and newer). Release 0.14.0 is the last universal macOS build; later releases run only on Apple silicon. All three use the same `paper-app` and the same PDFium build. The plan of 2026-10-28 was WinUI 3 on Windows and GTK 4 on Linux after a macOS 1.0, and the GPUI app replaced that plan.
