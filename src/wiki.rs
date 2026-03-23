//! Factorio wiki API client.
//!
//! Wraps the MediaWiki Action API exposed at `https://wiki.factorio.com/api.php`
//! and provides two high-level operations:
//!
//! 1. [`WikiClient::get_category_members`] – paginate through every page title
//!    in a wiki category (namespace 0 only, so sub-categories are skipped).
//!
//! 2. [`WikiClient::get_infobox_wikitexts`] – batch-fetch the raw wikitext for
//!    a list of `Infobox:<title>` pages, returning a map from item name to
//!    wikitext string.
//!
//! Both methods transparently follow MediaWiki's continuation tokens so the
//! caller never has to think about pagination.

use std::collections::HashMap;
use std::time::Duration;

use anyhow::{bail, Context};
use reqwest::{Client, StatusCode};
use serde_json::Value;

// ---------------------------------------------------------------------------
// Constants
// ---------------------------------------------------------------------------

const API_URL: &str = "https://wiki.factorio.com/api.php";

/// Maximum number of titles that can be sent in a single `action=query` call.
/// MediaWiki's hard limit is 50 for unprivileged users.
const BATCH_SIZE: usize = 50;

/// Polite delay between successive HTTP requests so we don't hammer the wiki.
const REQUEST_DELAY: Duration = Duration::from_millis(200);

// ---------------------------------------------------------------------------
// Client
// ---------------------------------------------------------------------------

/// Async HTTP client for the Factorio wiki MediaWiki API.
pub struct WikiClient {
    client: Client,
}

impl WikiClient {
    /// Construct a new client.  Panics if the underlying `reqwest::Client`
    /// cannot be built (which only happens when TLS initialisation fails).
    pub fn new() -> Self {
        let client = Client::builder()
            // Identify ourselves politely to the wiki server.
            .user_agent(concat!(
                env!("CARGO_PKG_NAME"),
                "/",
                env!("CARGO_PKG_VERSION"),
                " (Rust; +https://github.com/factorio-recipes)"
            ))
            // Give up after 30 s on any single request.
            .timeout(Duration::from_secs(30))
            .build()
            .expect("Failed to build reqwest HTTP client");

        Self { client }
    }

    // -----------------------------------------------------------------------
    // Public API
    // -----------------------------------------------------------------------

    /// Return the display titles of every page in `category` that lives in the
    /// main namespace (ns = 0).  Sub-categories (ns = 14) are excluded.
    ///
    /// `category` should be given in the form `"Category:Intermediate_products"`
    /// (with or without the `Category:` prefix – both are accepted by
    /// MediaWiki).
    ///
    /// This method automatically follows the `cmcontinue` pagination token
    /// returned by the API until all members have been retrieved.
    pub async fn get_category_members(&self, category: &str) -> anyhow::Result<Vec<String>> {
        let mut members: Vec<String> = Vec::new();
        let mut continuation: Option<String> = None;
        let mut page_num = 0usize;

        loop {
            page_num += 1;

            // Build the query parameter list.  We add `cmcontinue` only when
            // we already have a token from a previous response.
            let mut params: Vec<(&str, String)> = vec![
                ("action", "query".into()),
                ("list", "categorymembers".into()),
                ("cmtitle", category.to_owned()),
                // 500 is the maximum for unprivileged users.
                ("cmlimit", "500".into()),
                // Restrict to main namespace (0) so we skip sub-category pages.
                ("cmnamespace", "0".into()),
                ("format", "json".into()),
            ];

            if let Some(ref token) = continuation {
                params.push(("cmcontinue", token.clone()));
            }

            let response = self.get_json(&params).await.with_context(|| {
                format!("fetching category members page {page_num} for {category:?}")
            })?;

            // Extract the array of member objects.
            let cms = response["query"]["categorymembers"]
                .as_array()
                .with_context(|| {
                    format!("missing query.categorymembers in API response for {category:?}")
                })?;

            for cm in cms {
                if let Some(title) = cm["title"].as_str() {
                    members.push(title.to_owned());
                }
            }

            // Check whether there is another page to fetch.
            match response["continue"]["cmcontinue"].as_str() {
                Some(token) => {
                    continuation = Some(token.to_owned());
                    // Be polite to the wiki server.
                    tokio::time::sleep(REQUEST_DELAY).await;
                }
                None => break,
            }
        }

        Ok(members)
    }

    /// Batch-fetch the raw wikitext for every `Infobox:<name>` page whose name
    /// appears in `item_names`.
    ///
    /// The result maps **item display name** (e.g. `"Iron plate"`) to the raw
    /// wikitext of its `Infobox:` page.  Entries whose infobox page does not
    /// exist on the wiki are silently omitted from the map.
    ///
    /// Requests are grouped into batches of [`BATCH_SIZE`] to stay within
    /// MediaWiki's per-request title limit.
    pub async fn get_infobox_wikitexts(
        &self,
        item_names: &[&str],
    ) -> anyhow::Result<HashMap<String, String>> {
        let mut results: HashMap<String, String> = HashMap::new();

        let total_batches = item_names.chunks(BATCH_SIZE).count();

        for (batch_idx, chunk) in item_names.chunks(BATCH_SIZE).enumerate() {
            println!(
                "  Fetching infobox batch {}/{} ({} pages) …",
                batch_idx + 1,
                total_batches,
                chunk.len()
            );

            // Build a pipe-separated list of Infobox titles.
            let titles: Vec<String> = chunk.iter().map(|name| format!("Infobox:{name}")).collect();
            let titles_param = titles.join("|");

            let params: Vec<(&str, String)> = vec![
                ("action", "query".into()),
                ("prop", "revisions".into()),
                ("rvprop", "content".into()),
                ("redirects", "1".into()),
                // Request the modern slot-based format to suppress the
                // deprecation warning MediaWiki emits for the legacy format.
                ("rvslots", "main".into()),
                ("titles", titles_param),
                ("format", "json".into()),
            ];

            let response = self
                .get_json(&params)
                .await
                .with_context(|| format!("fetching infobox batch {}", batch_idx + 1))?;

            // Build a map of target title -> source title using the "redirects" array
            let mut redirect_map: HashMap<String, Vec<String>> = HashMap::new();
            if let Some(redirects) = response["query"]["redirects"].as_array() {
                for r in redirects {
                    if let (Some(from), Some(to)) = (r["from"].as_str(), r["to"].as_str()) {
                        redirect_map.entry(to.to_owned()).or_default().push(from.to_owned());
                    }
                }
            }

            let pages = match response["query"]["pages"].as_object() {
                Some(p) => p,
                None => {
                    eprintln!(
                        "  [wiki] no pages object in batch {} response; skipping",
                        batch_idx + 1
                    );
                    continue;
                }
            };

            for (_page_id, page) in pages {
                // Pages that don't exist have a "missing" key.
                if page.get("missing").is_some() {
                    continue;
                }

                // The title is e.g. "Infobox:Oil refinery".
                let target_title = match page["title"].as_str() {
                    Some(t) => t,
                    None => continue,
                };

                // Try the modern rvslots format first
                let wikitext = extract_wikitext(&page["revisions"][0]);

                match wikitext {
                    Some(wt) if !wt.is_empty() => {
                        let mut aliases: Vec<&str> = vec![target_title];
                        if let Some(sources) = redirect_map.get(target_title) {
                            aliases.extend(sources.iter().map(String::as_str));
                        }

                        for requested_title in aliases {
                            let item_name = requested_title
                                .strip_prefix("Infobox:")
                                .unwrap_or(requested_title)
                                .to_owned();
                            results.insert(item_name, wt.to_owned());
                        }
                    }
                    _ => {
                        eprintln!("  [wiki] empty/missing wikitext for {target_title:?}");
                    }
                }
            }

            if batch_idx + 1 < total_batches {
                tokio::time::sleep(REQUEST_DELAY).await;
            }
        }

        Ok(results)
    }

    /// Batch-fetch raw wikitext for regular wiki pages in the main namespace.
    ///
    /// The result is keyed by the originally requested page title. Redirects are
    /// resolved automatically, and the resolved page content is returned for
    /// every requested alias that points to that page.
    pub async fn get_page_wikitexts(
        &self,
        page_titles: &[&str],
    ) -> anyhow::Result<HashMap<String, String>> {
        let mut results: HashMap<String, String> = HashMap::new();

        let total_batches = page_titles.chunks(BATCH_SIZE).count();

        for (batch_idx, chunk) in page_titles.chunks(BATCH_SIZE).enumerate() {
            println!(
                "  Fetching page batch {}/{} ({} pages) ...",
                batch_idx + 1,
                total_batches,
                chunk.len()
            );

            let titles_param = chunk.join("|");
            let params: Vec<(&str, String)> = vec![
                ("action", "query".into()),
                ("prop", "revisions".into()),
                ("rvprop", "content".into()),
                ("redirects", "1".into()),
                ("rvslots", "main".into()),
                ("titles", titles_param),
                ("format", "json".into()),
            ];

            let response = self
                .get_json(&params)
                .await
                .with_context(|| format!("fetching page batch {}", batch_idx + 1))?;

            let mut redirect_map: HashMap<String, Vec<String>> = HashMap::new();
            if let Some(redirects) = response["query"]["redirects"].as_array() {
                for r in redirects {
                    if let (Some(from), Some(to)) = (r["from"].as_str(), r["to"].as_str()) {
                        redirect_map.entry(to.to_owned()).or_default().push(from.to_owned());
                    }
                }
            }

            let pages = match response["query"]["pages"].as_object() {
                Some(p) => p,
                None => {
                    eprintln!(
                        "  [wiki] no pages object in page batch {} response; skipping",
                        batch_idx + 1
                    );
                    continue;
                }
            };

            for (_page_id, page) in pages {
                if page.get("missing").is_some() {
                    continue;
                }

                let target_title = match page["title"].as_str() {
                    Some(t) => t,
                    None => continue,
                };

                let wikitext = extract_wikitext(&page["revisions"][0]);
                match wikitext {
                    Some(wt) if !wt.is_empty() => {
                        let mut aliases: Vec<&str> = vec![target_title];
                        if let Some(sources) = redirect_map.get(target_title) {
                            aliases.extend(sources.iter().map(String::as_str));
                        }

                        for requested_title in aliases {
                            results.insert(requested_title.to_owned(), wt.to_owned());
                        }
                    }
                    _ => {
                        eprintln!("  [wiki] empty/missing wikitext for {target_title:?}");
                    }
                }
            }

            if batch_idx + 1 < total_batches {
                tokio::time::sleep(REQUEST_DELAY).await;
            }
        }

        Ok(results)
    }

    /// Extract the raw wikitext string from a single revision JSON object.
    pub async fn get_image_url(&self, filename: &str) -> anyhow::Result<Option<String>> {
        let params = vec![
            ("action", "query".into()),
            ("titles", format!("File:{}", filename)),
            ("prop", "imageinfo".into()),
            ("iiprop", "url".into()),
            ("format", "json".into()),
        ];

        let response = self.get_json(&params).await?;
        let pages = response["query"]["pages"].as_object().context("missing query.pages")?;
        
        for (_id, page) in pages {
            if let Some(info) = page["imageinfo"].as_array().and_then(|a| a.get(0)) {
                if let Some(url) = info["url"].as_str() {
                    return Ok(Some(url.to_owned()));
                }
            }
        }

        Ok(None)
    }

    /// Download a file from `url` and save it to `dest_path`.
    pub async fn download_image(&self, url: &str, dest_path: &std::path::Path) -> anyhow::Result<()> {
        let response = self.client.get(url).send().await?;
        if !response.status().is_success() {
            bail!("Failed to download image from {}: HTTP {}", url, response.status());
        }

        let content = response.bytes().await?;
        std::fs::write(dest_path, content)?;
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Internal helpers
    // -----------------------------------------------------------------------

    /// Fire a GET request to the MediaWiki API with the given query parameters
    /// and deserialise the response body as JSON.
    ///
    /// Retries once on transient HTTP 429 / 503 responses after a short back-
    /// off to handle momentary rate-limiting by the wiki server.
    async fn get_json(&self, params: &[(&str, String)]) -> anyhow::Result<Value> {
        const MAX_ATTEMPTS: u32 = 3;

        let mut last_err: Option<anyhow::Error> = None;

        for attempt in 1..=MAX_ATTEMPTS {
            let result = self.client.get(API_URL).query(params).send().await;

            let response = match result {
                Ok(r) => r,
                Err(e) => {
                    let msg =
                        format!("HTTP request failed (attempt {attempt}/{MAX_ATTEMPTS}): {e}");
                    eprintln!("  [wiki] {msg}");
                    last_err = Some(anyhow::anyhow!(msg));
                    if attempt < MAX_ATTEMPTS {
                        tokio::time::sleep(Duration::from_secs(2u64.pow(attempt))).await;
                    }
                    continue;
                }
            };

            let status = response.status();

            // Retry on rate-limit or temporary server error.
            if status == StatusCode::TOO_MANY_REQUESTS || status == StatusCode::SERVICE_UNAVAILABLE
            {
                let backoff = Duration::from_secs(2u64.pow(attempt));
                eprintln!(
                    "  [wiki] HTTP {status} – backing off for {}s (attempt {attempt}/{MAX_ATTEMPTS})",
                    backoff.as_secs()
                );
                last_err = Some(anyhow::anyhow!("HTTP {status} from wiki API"));
                if attempt < MAX_ATTEMPTS {
                    tokio::time::sleep(backoff).await;
                }
                continue;
            }

            if !status.is_success() {
                bail!("Wiki API returned HTTP {status}");
            }

            let json: Value = response
                .json()
                .await
                .context("failed to deserialise API response as JSON")?;

            // MediaWiki surfaces API-level errors inside the JSON body.
            if let Some(err_obj) = json.get("error") {
                bail!(
                    "MediaWiki API error: {}",
                    err_obj["info"]
                        .as_str()
                        .unwrap_or_else(|| err_obj.to_string().leak())
                );
            }

            return Ok(json);
        }

        Err(last_err.unwrap_or_else(|| anyhow::anyhow!("all retry attempts exhausted")))
    }
}

// ---------------------------------------------------------------------------
// Wikitext extraction
// ---------------------------------------------------------------------------

/// Extract the raw wikitext string from a single revision JSON object.
///
/// MediaWiki supports two formats depending on whether `rvslots=main` was
/// requested:
///
/// * **Modern** (slot-based): `revision.slots.main["*"]`
/// * **Legacy** (deprecated): `revision["*"]`
///
/// We try the modern format first and fall back to legacy so the client works
/// regardless of which format the server chooses to return.
fn extract_wikitext(revision: &Value) -> Option<&str> {
    // Modern slot-based format (rvslots=main).
    if let Some(text) = revision["slots"]["main"]["*"].as_str() {
        return Some(text);
    }

    // Legacy format (deprecated but still supported).
    if let Some(text) = revision["*"].as_str() {
        return Some(text);
    }

    None
}

// ---------------------------------------------------------------------------
// Unit tests (pure logic only – no network access)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn extract_wikitext_modern_format() {
        let rev = json!({
            "slots": {
                "main": {
                    "*": "{{Infobox\n|recipe = Time, 1 + Iron ore, 1\n}}"
                }
            }
        });
        assert_eq!(
            extract_wikitext(&rev),
            Some("{{Infobox\n|recipe = Time, 1 + Iron ore, 1\n}}")
        );
    }

    #[test]
    fn extract_wikitext_legacy_format() {
        let rev = json!({
            "*": "{{Infobox\n|prototype-type = item\n}}"
        });
        assert_eq!(
            extract_wikitext(&rev),
            Some("{{Infobox\n|prototype-type = item\n}}")
        );
    }

    #[test]
    fn extract_wikitext_missing_returns_none() {
        let rev = json!({ "contentformat": "text/x-wiki" });
        assert!(extract_wikitext(&rev).is_none());
    }

    #[test]
    fn extract_wikitext_modern_takes_priority_over_legacy() {
        // If somehow both formats are present, modern wins.
        let rev = json!({
            "slots": { "main": { "*": "modern" } },
            "*": "legacy"
        });
        assert_eq!(extract_wikitext(&rev), Some("modern"));
    }
}
