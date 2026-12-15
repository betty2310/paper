//! Metadata lookup for DOIs and arXiv IDs.
//!
//! `Resolver::lookup` runs the pipeline from `docs/ARCHITECTURE.md`: Crossref
//! first, then DOI content negotiation (CSL JSON) for DataCite DOIs such as
//! arXiv and Zenodo. Each source's raw response comes back as a `SourceRecord`
//! so the engine can keep it. Everything is blocking and meant to run on an
//! engine thread; `HttpClient` is a trait so tests never touch the network.
//!
//! `Resolver::find_pdf` looks for an open access PDF in arXiv, OpenAlex,
//! Unpaywall, and Europe PMC, and downloads the first real PDF it finds.
//!
//! `Resolver::search_title` and `Resolver::read_first_page` are the network
//! steps of identifying a PDF that does not print its DOI.
//!
//! `Resolver::openalex_work` and `Resolver::choose_topics` pick a paper's
//! automatic tags from the library's topic list.
//!
//! `Resolver::openalex_cited_work` reads the works a paper cites, to give
//! the entries of its reference list an identifier.
//!
//! `Resolver::work_preview` and `Resolver::openalex_works` preview works
//! the user has not added, such as a DOI printed in a PDF and its related
//! works.

mod crossref;
mod csl;
mod http;
mod identify;
mod pdf;
mod preview;
mod rate_limit;
mod references;
mod resolver;
#[cfg(any(test, feature = "testing"))]
pub mod testing;
mod text;
mod topics;

pub use crossref::SOURCE as CROSSREF;
pub use http::{Contact, HttpClient, Response, USER_AGENT_PRODUCT, UreqClient};
pub use identify::{
    CROSSREF_SEARCH, MESSAGES_URL, MODEL, MODEL_SOURCE, PageReading, TitleMatch, TitleSearch,
};
pub use pdf::{FoundPdf, OPENALEX, PdfQuery, PdfSearch, is_pdf, openalex_work_url};
pub use preview::{MAX_RELATED, openalex_preview_url, openalex_works_url, work_preview};
pub use references::{
    CitedWork, OPENALEX_REFERENCES, cited_work, openalex_cited_work_url, referenced_work_ids,
};
pub use resolver::{Lookup, Resolver};
pub use topics::{
    JEV_MODEL, JEV_SOURCE, MAX_TOPICS, MIN_PROBABILITY, OpenAlexWork, PaperText, SYSTEM_ONE_URL,
    TopicChoice,
};

/// The Crossref search URL `Resolver::search_title` asks, for scripting
/// answers in tests.
pub fn title_search_url(query: &str, email: Option<&str>) -> String {
    crossref::search_url(query, email)
}

/// Errors from the lookup pipeline. The engine maps them onto `PaperError`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FetchError {
    /// The request did not complete: offline, DNS, TLS, or timeout.
    #[error("{message}")]
    Network { message: String },
    /// The server answered with a status the pipeline does not handle.
    #[error("{url} answered {status}")]
    Status { status: u16, url: String },
    /// The body was not the JSON the pipeline expected.
    #[error("could not read the response from {api}: {message}")]
    Parse { api: String, message: String },
    /// No source knows this DOI.
    #[error("no metadata found for {doi}")]
    NotFound { doi: String },
    /// No source offers an open access PDF for this paper.
    #[error("no open access PDF found for {doi}")]
    NoPdf { doi: String },
}
