//! A short preview of a work the user has not added: its title, authors,
//! venue, year, abstract, and the works OpenAlex relates to it. The reader
//! shows it for a DOI printed in a PDF or for a cited work. OpenAlex has all
//! of it in one free record; a DOI OpenAlex does not know falls back to the
//! metadata lookup (Crossref, then doi.org).

use paper_core::WorkPreview;
use paper_ids::Identifier;
use serde_json::Value;

use crate::FetchError;
use crate::crossref::percent_encode_path;
use crate::http::Contact;
use crate::pdf::OPENALEX;
use crate::resolver::Resolver;
use crate::topics::abstract_from_index;

/// The fields a preview reads, so OpenAlex sends no more.
const FIELDS: &str = "id,doi,ids,title,publication_year,authorships,primary_location,locations,abstract_inverted_index,cited_by_count,related_works";
/// The fields of a related work: no abstract and no related works of its own.
const RELATED_FIELDS: &str =
    "id,doi,ids,title,publication_year,authorships,primary_location,locations,cited_by_count";
/// Related works shown at most. OpenAlex lists about ten.
pub const MAX_RELATED: usize = 10;

/// The OpenAlex record of a DOI, with only the fields a preview reads.
pub fn openalex_preview_url(doi: &str, api_key: Option<&str>) -> String {
    with_key(
        format!(
            "https://api.openalex.org/works/https://doi.org/{}?select={FIELDS}",
            percent_encode_path(doi)
        ),
        api_key,
    )
}

/// One OpenAlex list request for several works by id, such as `W2963403868`.
pub fn openalex_works_url(ids: &[String], api_key: Option<&str>) -> String {
    with_key(
        format!(
            "https://api.openalex.org/works?filter=ids.openalex:{}&select={RELATED_FIELDS}&per_page={MAX_RELATED}",
            ids.join("|")
        ),
        api_key,
    )
}

fn with_key(mut url: String, api_key: Option<&str>) -> String {
    if let Some(key) = api_key.filter(|key| !key.is_empty()) {
        url.push_str(&format!("&api_key={key}"));
    }
    url
}

/// A preview from an OpenAlex work record. `None` without a title.
pub fn work_preview(work: &Value) -> Option<WorkPreview> {
    let title = crate::text::collapse_whitespace(work["title"].as_str()?);
    if title.is_empty() {
        return None;
    }
    let short_id = |url: &str| url.rsplit('/').next().map(str::to_string);
    let doi = work["doi"].as_str().and_then(paper_ids::normalize_doi);
    let arxiv_id = work["ids"]["arxiv"]
        .as_str()
        .and_then(paper_ids::normalize_arxiv_id)
        .or_else(|| Identifier::Doi(doi.clone()?).arxiv_id());
    let authors = work["authorships"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|authorship| authorship["author"]["display_name"].as_str())
        .map(str::to_string)
        .collect();
    // The primary location of an arXiv preprint often has no source; any
    // other location's name is better than none.
    let venue = std::iter::once(&work["primary_location"])
        .chain(work["locations"].as_array().into_iter().flatten())
        .find_map(|location| location["source"]["display_name"].as_str())
        .map(str::to_string);
    Some(WorkPreview {
        doi,
        arxiv_id,
        openalex_id: work["id"].as_str().and_then(short_id),
        title,
        authors,
        venue,
        year: work["publication_year"]
            .as_i64()
            .and_then(|year| i32::try_from(year).ok()),
        abstract_text: abstract_from_index(&work["abstract_inverted_index"]),
        cited_by_count: work["cited_by_count"]
            .as_u64()
            .and_then(|count| u32::try_from(count).ok()),
        related: work["related_works"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter_map(short_id)
            .take(MAX_RELATED)
            .collect(),
        item_id: None,
    })
}

impl Resolver {
    /// The preview of a DOI or arXiv ID: OpenAlex's record, or else what
    /// the metadata lookup finds. `NotFound` when no source knows it.
    pub fn work_preview(
        &self,
        identifier: &Identifier,
        api_key: Option<&str>,
        contact: &Contact,
    ) -> Result<WorkPreview, FetchError> {
        let doi = identifier.doi();
        let url = openalex_preview_url(&doi, api_key);
        let response = self.get(&url, &[("User-Agent", &contact.user_agent())])?;
        if response.is_success()
            && let Some(mut preview) = work_preview(&response.json(OPENALEX)?)
        {
            preview.doi.get_or_insert(doi);
            preview.arxiv_id = preview.arxiv_id.or(identifier.arxiv_id());
            return Ok(preview);
        }
        if !response.is_success() && response.status != 404 {
            return Err(FetchError::Status {
                status: response.status,
                url,
            });
        }
        let fields = self.lookup(identifier, contact)?.fields;
        Ok(WorkPreview {
            doi: fields.doi.or(Some(doi)),
            arxiv_id: fields.arxiv_id.or(identifier.arxiv_id()),
            title: fields.title,
            authors: fields
                .creators
                .iter()
                .map(|creator| creator.display_name())
                .filter(|name| !name.is_empty())
                .collect(),
            venue: fields.container_title.or(fields.container_short),
            year: fields.year,
            abstract_text: fields.abstract_text,
            ..WorkPreview::default()
        })
    }

    /// The previews of OpenAlex works by id, in the order of `ids`, in one
    /// request. Works OpenAlex no longer has are left out.
    pub fn openalex_works(
        &self,
        ids: &[String],
        api_key: Option<&str>,
        contact: &Contact,
    ) -> Result<Vec<WorkPreview>, FetchError> {
        let ids: Vec<String> = ids
            .iter()
            .filter(|id| id.starts_with('W') && id[1..].bytes().all(|b| b.is_ascii_digit()))
            .take(MAX_RELATED)
            .cloned()
            .collect();
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let url = openalex_works_url(&ids, api_key);
        let response = self.get(&url, &[("User-Agent", &contact.user_agent())])?;
        if !response.is_success() {
            return Err(FetchError::Status {
                status: response.status,
                url,
            });
        }
        let found: Vec<WorkPreview> = response.json(OPENALEX)?["results"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(work_preview)
            .collect();
        Ok(ids
            .iter()
            .filter_map(|id| {
                found
                    .iter()
                    .find(|work| work.openalex_id.as_deref() == Some(id))
                    .cloned()
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;

    use super::*;
    use crate::testing::FakeHttp;

    fn contact() -> Contact {
        Contact::new("test@example.com")
    }

    #[test]
    fn an_openalex_record_becomes_a_preview() {
        let work = json!({
            "id": "https://openalex.org/W2626778328",
            "doi": "https://doi.org/10.48550/ARXIV.1706.03762",
            "ids": {"arxiv": "https://arxiv.org/abs/1706.03762"},
            "title": "Attention  Is All\nYou Need",
            "publication_year": 2017,
            "authorships": [
                {"author": {"display_name": "Ashish Vaswani"}},
                {"author": {"display_name": "Noam Shazeer"}}
            ],
            "primary_location": {"source": null},
            "locations": [{"source": null}, {"source": {"display_name": "arXiv"}}],
            "abstract_inverted_index": {"The": [0], "dominant": [1], "models": [2]},
            "cited_by_count": 6000,
            "related_works": ["https://openalex.org/W1", "https://openalex.org/W2"]
        });
        let preview = work_preview(&work).expect("a preview");
        assert_eq!(preview.title, "Attention Is All You Need");
        assert_eq!(preview.doi.as_deref(), Some("10.48550/arxiv.1706.03762"));
        assert_eq!(preview.arxiv_id.as_deref(), Some("1706.03762"));
        assert_eq!(preview.openalex_id.as_deref(), Some("W2626778328"));
        assert_eq!(preview.authors, ["Ashish Vaswani", "Noam Shazeer"]);
        assert_eq!(
            preview.venue.as_deref(),
            Some("arXiv"),
            "the first named source"
        );
        assert_eq!(
            preview.abstract_text.as_deref(),
            Some("The dominant models")
        );
        assert_eq!(preview.related, ["W1", "W2"]);
        assert_eq!(work_preview(&json!({"title": " "})), None);
    }

    #[test]
    fn a_doi_openalex_does_not_know_falls_back_to_crossref() {
        let http = Arc::new(FakeHttp::new());
        let doi = "10.1000/unknown";
        http.route(&openalex_preview_url(doi, None), 404, b"{}".to_vec());
        let crossref = json!({"message": {
            "DOI": "10.1000/UNKNOWN",
            "title": ["A Crossref Only Work"],
            "author": [{"given": "Ada", "family": "Lovelace"}],
            "container-title": ["Journal of Tests"],
            "issued": {"date-parts": [[1843]]}
        }});
        http.route(
            &crate::crossref::work_url(doi, Some("test@example.com")),
            200,
            crossref.to_string().into_bytes(),
        );
        let resolver = Resolver::new(http);
        let preview = resolver
            .work_preview(&Identifier::Doi(doi.into()), None, &contact())
            .expect("found");
        assert_eq!(preview.title, "A Crossref Only Work");
        assert_eq!(preview.authors, ["Ada Lovelace"]);
        assert_eq!(preview.venue.as_deref(), Some("Journal of Tests"));
        assert_eq!(preview.year, Some(1843));
        assert_eq!(preview.openalex_id, None);
    }

    #[test]
    fn related_works_come_back_in_openalex_order_in_one_request() {
        let http = Arc::new(FakeHttp::new());
        let ids = vec!["W2".to_string(), "W1".to_string(), "not-an-id".to_string()];
        let wanted = vec!["W2".to_string(), "W1".to_string()];
        // OpenAlex sorts by citations, not by the order asked.
        let answer = json!({"results": [
            {"id": "https://openalex.org/W1", "title": "One"},
            {"id": "https://openalex.org/W2", "title": "Two"}
        ]});
        http.route(
            &openalex_works_url(&wanted, None),
            200,
            answer.to_string().into_bytes(),
        );
        let resolver = Resolver::new(http.clone());
        let works = resolver.openalex_works(&ids, None, &contact()).unwrap();
        let titles: Vec<&str> = works.iter().map(|work| work.title.as_str()).collect();
        assert_eq!(titles, ["Two", "One"]);
        assert_eq!(http.requests().len(), 1);
    }
}
