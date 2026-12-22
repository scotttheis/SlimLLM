//! Built-in internet tools (user request 2026-11-11): `internet__search` and
//! `internet__fetch`. They run inside SlimLLM, not in an MCP server, and the tool loop runs
//! them without asking when the front end switched the internet on (the user's choice:
//! "no limits if it is clicked, and no questions asked"). Results are untrusted data for
//! the model, like MCP results (the project plan Rule 16).
//!
//! Search is a chain (see `web_search.rs`): Exa, then Firecrawl (both free without a key),
//! then the user's SearXNG server, Tavily (with a key), DuckDuckGo and Wikipedia. Each is
//! skipped when not set up or when it fails, and limits are respected: after DuckDuckGo's bot check it is left alone for a while.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use reqwest::Url;
use rmcp::model::{JsonObject, Tool};
use serde_json::{Value, json};

use crate::web_text::{html_title, html_to_text};

#[path = "web_search.rs"]
mod search;

pub const SEARCH: &str = "internet__search";
pub const FETCH: &str = "internet__fetch";
const EXA: &str = "https://mcp.exa.ai/mcp";
const FIRECRAWL: &str = "https://api.firecrawl.dev/v2/search";
const DUCKDUCKGO: &str = "https://html.duckduckgo.com/html/";
const TAVILY: &str = "https://api.tavily.com/search";
const WIKIPEDIA: &str = "https://en.wikipedia.org/w/api.php";
/// Browsers' user agent: some sites refuse unknown clients.
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                          (KHTML, like Gecko) Chrome/130.0 Safari/537.36";
const DEFAULT_RESULTS: usize = 8;
/// Start of the error when DuckDuckGo answers with its bot check (too many searches).
pub const THROTTLED: &str = "DuckDuckGo is limiting searches right now";
/// Start of the error when every search engine in the chain failed.
pub const SEARCH_DOWN: &str = "No search engine could answer right now";
/// Characters of a page per fetch, unless the model asks for another amount. Longer pages
/// are read in parts with `start`.
const DEFAULT_CHARS: usize = 20_000;
/// Most bytes read from one response, so a huge download cannot fill the memory.
const MAX_BYTES: usize = 10 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct WebTools {
    http: reqwest::Client,
    /// Exa's hosted search, used without a key.
    exa: Option<String>,
    /// Firecrawl's search, used without a key.
    firecrawl: Option<String>,
    /// DuckDuckGo's HTML search page.
    duckduckgo: String,
    /// The user's SearXNG server (base address), tried first.
    searxng: Option<String>,
    /// Tavily's address and the user's key.
    tavily: Option<(String, String)>,
    /// Wikipedia's search API, the last resort.
    wikipedia: Option<String>,
    /// DuckDuckGo is not asked again before this time (after its bot check).
    duck_rest_until: Arc<Mutex<Option<Instant>>>,
}

/// Reads a Tavily key: the `TAVILY_API_KEY` variable, else the first line of `file` that is
/// not empty or a `#` comment. `None` when neither has one.
pub fn tavily_key(file: Option<&std::path::Path>) -> Option<String> {
    let usable = |key: &str| (!key.is_empty()).then(|| key.to_owned());
    if let Some(key) = std::env::var("TAVILY_API_KEY")
        .ok()
        .and_then(|k| usable(k.trim()))
    {
        return Some(key);
    }
    let text = std::fs::read_to_string(file?).ok()?;
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with('#'))
        .and_then(usable)
}

impl WebTools {
    /// Exa, Firecrawl, DuckDuckGo and Wikipedia; add SearXNG and Tavily with the `with_`
    /// methods.
    pub fn new() -> Result<Self, String> {
        Ok(Self::with_search_url(DUCKDUCKGO)?
            .with_wikipedia_url(WIKIPEDIA)
            .with_exa_url(EXA)
            .with_firecrawl_url(FIRECRAWL))
    }

    /// Only a search page with DuckDuckGo's HTML layout (tests use a local one).
    pub fn with_search_url(search_url: &str) -> Result<Self, String> {
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(45))
            .build()
            .map_err(|e| format!("cannot start the HTTP client: {e}"))?;
        Ok(Self {
            http,
            exa: None,
            firecrawl: None,
            duckduckgo: search_url.to_owned(),
            searxng: None,
            tavily: None,
            wikipedia: None,
            duck_rest_until: Arc::default(),
        })
    }

    /// Leaves out Exa and Firecrawl (`[client] free_search = false`).
    #[must_use]
    pub fn without_free_search(mut self) -> Self {
        self.exa = None;
        self.firecrawl = None;
        self
    }

    /// Exa's search at `url`, tried first.
    #[must_use]
    pub fn with_exa_url(mut self, url: &str) -> Self {
        self.exa = Some(url.to_owned());
        self
    }

    /// Firecrawl's search at `url`, tried after Exa.
    #[must_use]
    pub fn with_firecrawl_url(mut self, url: &str) -> Self {
        self.firecrawl = Some(url.to_owned());
        self
    }

    /// Tries the SearXNG server at `base` (e.g. `http://192.168.0.20:8888`) after those.
    #[must_use]
    pub fn with_searxng(mut self, base: &str) -> Self {
        self.searxng = Some(base.trim_end_matches('/').to_owned());
        self
    }

    /// Searches with Tavily using `key` when SearXNG is not set up or fails.
    #[must_use]
    pub fn with_tavily(self, key: String) -> Self {
        self.with_tavily_url(TAVILY, key)
    }

    /// Tavily at another address (tests use a local one).
    #[must_use]
    pub fn with_tavily_url(mut self, url: &str, key: String) -> Self {
        self.tavily = Some((url.to_owned(), key));
        self
    }

    /// Wikipedia's search API at `url` as the last resort.
    #[must_use]
    pub fn with_wikipedia_url(mut self, url: &str) -> Self {
        self.wikipedia = Some(url.to_owned());
        self
    }

    /// The engines in the order they are tried, for logs and the UI.
    #[must_use]
    pub fn engines(&self) -> Vec<&'static str> {
        let mut names = Vec::new();
        if self.exa.is_some() {
            names.push("Exa");
        }
        if self.firecrawl.is_some() {
            names.push("Firecrawl");
        }
        if self.searxng.is_some() {
            names.push("SearXNG");
        }
        if self.tavily.is_some() {
            names.push("Tavily");
        }
        names.push("DuckDuckGo");
        if self.wikipedia.is_some() {
            names.push("Wikipedia");
        }
        names
    }

    /// Whether `name` is one of these tools.
    #[must_use]
    pub fn handles(name: &str) -> bool {
        name == SEARCH || name == FETCH
    }

    /// The tools as the model sees them.
    #[must_use]
    pub fn tools() -> Vec<(String, Tool)> {
        let tool = |name: &str, description: &str, schema: Value| {
            let Value::Object(schema) = schema else {
                unreachable!("schemas are objects")
            };
            let tool = Tool::new(name.to_owned(), description.to_owned(), Arc::new(schema));
            (name.to_owned(), tool)
        };
        vec![
            tool(
                SEARCH,
                "Search the internet. Returns result titles, links and short snippets. \
                 Read a result with internet__fetch.",
                json!({"type": "object", "properties": {
                    "query": {"type": "string", "description": "What to search for"},
                    "max_results": {"type": "integer", "description": "How many results (default 8)"}
                }, "required": ["query"]}),
            ),
            tool(
                FETCH,
                "Read a web page or text file from the internet. Returns the page as plain \
                 text, with links as [text](url) so you can follow them. Long pages come in \
                 parts: call again with `start` to read on.",
                json!({"type": "object", "properties": {
                    "url": {"type": "string", "description": "The http or https address"},
                    "start": {"type": "integer", "description": "Character to start at (default 0)"},
                    "max_chars": {"type": "integer", "description": "How many characters to return (default 20000)"}
                }, "required": ["url"]}),
            ),
        ]
    }

    /// Runs a call. `Err` is a message for the model (the loop marks it as an error).
    pub async fn call(&self, name: &str, arguments: &JsonObject) -> Result<String, String> {
        let text = |key: &str| arguments.get(key).and_then(Value::as_str).map(str::trim);
        let number = |key: &str| {
            arguments
                .get(key)
                .and_then(|v| v.as_u64().or_else(|| v.as_str()?.trim().parse().ok()))
                .map(|n| usize::try_from(n).unwrap_or(usize::MAX))
        };
        match name {
            SEARCH => {
                let query = text("query")
                    .filter(|q| !q.is_empty())
                    .ok_or("`query` is missing")?;
                let max = number("max_results").unwrap_or(DEFAULT_RESULTS).max(1);
                self.search(query, max).await
            }
            FETCH => {
                let url = text("url")
                    .filter(|u| !u.is_empty())
                    .ok_or("`url` is missing")?;
                let start = number("start").unwrap_or(0);
                let max = number("max_chars").unwrap_or(DEFAULT_CHARS).max(1);
                self.fetch(url, start, max).await
            }
            other => Err(format!("there is no internet tool named '{other}'")),
        }
    }

    async fn fetch(&self, address: &str, start: usize, max: usize) -> Result<String, String> {
        let url = Url::parse(address)
            .or_else(|_| Url::parse(&format!("https://{address}")))
            .map_err(|e| format!("not a valid address: {e}"))?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err("only http and https addresses can be read".into());
        }
        let (status, final_url, content_type, body) = self.get(url).await?;
        let cut = body.len() >= MAX_BYTES;
        let raw = String::from_utf8_lossy(&body);
        let kind = content_type.to_ascii_lowercase();
        let looks_html = kind.contains("html")
            || (kind.is_empty()
                && raw.trim_start().get(..20).is_some_and(|h| {
                    h.to_ascii_lowercase().starts_with("<!doctype") || h.starts_with("<html")
                }));
        let textual = looks_html
            || kind.is_empty()
            || kind.starts_with("text/")
            || ["json", "xml", "javascript", "csv", "yaml", "markdown"]
                .iter()
                .any(|t| kind.contains(t));
        if !textual {
            return Err(format!(
                "{final_url} is {content_type} ({} bytes), not text; it cannot be read here",
                body.len()
            ));
        }
        let (title, text) = if looks_html {
            (html_title(&raw), html_to_text(&raw, Some(&final_url)))
        } else {
            (None, raw.into_owned())
        };
        let mut out = format!("URL: {final_url}\nStatus: {status}\n");
        if let Some(title) = title {
            out.push_str(&format!("Title: {title}\n"));
        }
        out.push_str(&page_part(&text, start, max));
        if cut {
            out.push_str("\n[The download stopped at 10 MB; the rest of the file is not here.]");
        }
        Ok(out)
    }

    /// GET with a size cap: status, final URL (after redirects), content type, body.
    async fn get(&self, url: Url) -> Result<(reqwest::StatusCode, Url, String, Vec<u8>), String> {
        let mut response = self
            .http
            .get(url.clone())
            .send()
            .await
            .map_err(|e| format!("cannot reach {url}: {}", error_chain(&e)))?;
        let status = response.status();
        let final_url = response.url().clone();
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_owned();
        let mut body = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| format!("download from {final_url} failed: {}", error_chain(&e)))?
        {
            body.extend_from_slice(&chunk);
            if body.len() >= MAX_BYTES {
                body.truncate(MAX_BYTES);
                break;
            }
        }
        Ok((status, final_url, content_type, body))
    }
}

/// The error and its causes on one line ("error sending request: ... : dns error").
fn error_chain(error: &dyn std::error::Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(&format!(": {cause}"));
        source = cause.source();
    }
    text
}

/// Characters `start..start + max` of the text, with a note on where to go on.
pub(crate) fn page_part(text: &str, start: usize, max: usize) -> String {
    let total = text.chars().count();
    if start >= total && total > 0 {
        return format!("The page has {total} characters; there is nothing after {start}.");
    }
    let part: String = text.chars().skip(start).take(max).collect();
    let end = start + part.chars().count();
    let mut out = String::new();
    if start > 0 || end < total {
        out.push_str(&format!("Characters {start}-{end} of {total}\n"));
    }
    out.push('\n');
    out.push_str(&part);
    if end < total {
        out.push_str(&format!(
            "\n\n[{} more characters: call {FETCH} again with start={end}]",
            total - end
        ));
    }
    out
}

#[cfg(test)]
#[path = "web_tests.rs"]
mod tests;
