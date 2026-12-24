//! Domain types, SQLite storage, the `Library` service, and settings.
//!
//! This crate depends on nothing else in the workspace and knows nothing about
//! the network or any UI toolkit. `paper-fetch` fills the types defined here,
//! and `paper-engine` wraps `Library` and `SettingsStore` into the public API.

mod error;
mod library;
mod settings;
pub mod time;
mod types;

pub use error::PaperError;
pub use library::{
    DoiMatch, LIBRARY_DB_NAME, LIBRARY_FILES_DIR, Library, PdfMatch, RECENTLY_ADDED_DAYS, file_url,
    format_authors, sha256_hex,
};
pub use settings::{MAX_RECENT_LIBRARIES, PinnedBox, Settings, SettingsStore, WindowState};
pub use types::*;
