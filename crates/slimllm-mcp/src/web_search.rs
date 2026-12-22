//! `internet__search`: a chain of search engines, tried in this order until one answers:
//!
//! 1. Exa's hosted search (no key; a free rate limit).
//! 2. Firecrawl's search (no key; a free daily limit per internet connection).
//! 3. SearXNG, the user's own server (no key, no quota; it asks many engines itself).
//! 4. Tavily, with the user's key (made for AI models: a short answer plus page text).
//! 5. DuckDuckGo's HTML page (no key). After its bot check it is left alone for
//!    [`DUCK_REST`]; SlimLLM never tries to get around the check.
//! 6. Wikipedia's search API (no key, generous limits; facts and topics, not news pages).
//!
//! An engine that is not set up is skipped. The model is told which engine answered and
//! why the ones before it did not.

use std::time::{Duration, Instant};

use reqwest::Url;
use serde_json::{Value, json};

use super::{FETCH, SEARCH_DOWN, THROTTLED, WebTools, error_chain};
use crate::web_text::{SearchHit, html_to_text, parse_duckduckgo};

/// How long DuckDuckGo is left alone after its bot check.
const DUCK_REST: Duration = Duration::from_secs(5 * 60);
/// Tavily returns at most this many results.
const TAVILY_MAX: usize = 20;
/// Exa and Firecrawl send page text; this much of it per result keeps a search within a
/// small model's context.
const SNIPPET_CHARS: usize = 1000;
/// Most results asked of Exa and Firecrawl.
const KEYLESS_MAX: usize = 10;
/// Wikipedia asks API users to name their program instead of posing as a browser.
const WIKIPEDIA_AGENT: &str = "SlimLLM/0.1 (personal desktop AI chat app)";

/// What one engine found.
struct Found {
    engine: &'static str,
    answer: Option<String>,
    hits: Vec<SearchHit>,
}

impl WebTools {
    pub(super) async fn search(&self, query: &str, max: usize) -> Result<String, String> {
        let mut failed: Vec<String> = Vec::new();
        if let Some(url) = &self.exa {
            match self.exa(url, query, max).await {
                Ok(found) => return Ok(format_found(query, &found, &failed)),
                Err(error) => failed.push(format!("Exa: {error}")),
            }
        }
        if let Some(url) = &self.firecrawl {
            match self.firecrawl(url, query, max).await {
                Ok(found) => return Ok(format_found(query, &found, &failed)),
                Err(error) => failed.push(format!("Firecrawl: {error}")),
            }
        }
        if let Some(base) = &self.searxng {
            match self.searxng(base, query, max).await {
                Ok(found) => return Ok(format_found(query, &found, &failed)),
                Err(error) => failed.push(format!("SearXNG: {error}")),
            }
        }
        if let Some((url, key)) = &self.tavily {
            match self.tavily(url, key, query, max).await {
                Ok(found) => return Ok(format_found(query, &found, &failed)),
                Err(error) => failed.push(format!("Tavily: {error}")),
            }
        }
        match self.duckduckgo(query, max).await {
            Ok(found) => return Ok(format_found(query, &found, &failed)),
            Err(error) => failed.push(format!("DuckDuckGo: {error}")),
        }
        if let Some(url) = &self.wikipedia {
            match self.wikipedia(url, query, max).await {
                Ok(found) => return Ok(format_found(query, &found, &failed)),
                Err(error) => failed.push(format!("Wikipedia: {error}")),
            }
        }
        Err(format!(
            "{SEARCH_DOWN} ({}). Answer with what you know and say it may be out of date, or \
             read a site you already know with {FETCH}.",
            failed.join("; ")
        ))
    }

    /// Exa's hosted MCP server: one `tools/call` request, no session and no key.
    async fn exa(&self, url: &str, query: &str, max: usize) -> Result<Found, String> {
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {
            "name": "web_search_exa",
            "arguments": {"query": query, "numResults": max.min(KEYLESS_MAX)}
        }});
        let response = self
            .http
            .post(url)
            .header(
                reqwest::header::ACCEPT,
                "application/json, text/event-stream",
            )
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("cannot reach it: {}", error_chain(&e)))?;
        let raw = keyless_body(response).await?;
        // The answer is JSON, or one server-sent event holding it.
        let found: Value = raw
            .lines()
            .filter_map(|line| line.strip_prefix("data:"))
            .find_map(|data| serde_json::from_str(data.trim()).ok())
            .or_else(|| serde_json::from_str(&raw).ok())
            .ok_or("unreadable answer")?;
        let text = found
            .pointer("/result/content/0/text")
            .and_then(Value::as_str);
        let refused = found.get("error").is_some()
            || found.pointer("/result/isError") == Some(&Value::Bool(true));
        if refused {
            let why = text
                .or_else(|| found.pointer("/error/message").and_then(Value::as_str))
                .unwrap_or("no reason given");
            return Err(format!("it refused the search: {}", shorten(why)));
        }
        let hits = exa_hits(text.unwrap_or_default());
        if hits.is_empty() {
            return Err("no results".into());
        }
        Ok(Found {
            engine: "Exa",
            answer: None,
            hits: hits.into_iter().take(max).collect(),
        })
    }

    async fn firecrawl(&self, url: &str, query: &str, max: usize) -> Result<Found, String> {
        let response = self
            .http
            .post(url)
            .json(&json!({"query": query, "limit": max.min(KEYLESS_MAX)}))
            .send()
            .await
            .map_err(|e| format!("cannot reach it: {}", error_chain(&e)))?;
        let raw = keyless_body(response).await?;
        let found: Value =
            serde_json::from_str(&raw).map_err(|e| format!("unreadable answer: {e}"))?;
        let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).map(str::to_owned);
        let hits = found
            .get("data")
            .map(|data| {
                results(data, "web", |r| SearchHit {
                    title: text(r, "title").unwrap_or_default(),
                    url: text(r, "url").unwrap_or_default(),
                    snippet: shorten(&text(r, "description").unwrap_or_default()),
                })
            })
            .unwrap_or_default();
        if hits.is_empty() {
            return Err("no results".into());
        }
        Ok(Found {
            engine: "Firecrawl",
            answer: None,
            hits: hits.into_iter().take(max).collect(),
        })
    }

    /// SearXNG's JSON API (`format=json` must be allowed in its settings.yml).
    async fn searxng(&self, base: &str, query: &str, max: usize) -> Result<Found, String> {
        let mut url = Url::parse(&format!("{base}/search"))
            .map_err(|e| format!("bad address '{base}': {e}"))?;
        url.query_pairs_mut()
            .append_pair("q", query)
            .append_pair("format", "json");
        let found = self.get_json(url, None).await.map_err(|e| {
            if e.contains("403") {
                format!(
                    "{e}; turn on JSON: add `- json` under `search: formats:` in its settings.yml"
                )
            } else {
                e
            }
        })?;
        let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).map(str::to_owned);
        // `answers` holds plain strings in older SearXNG and objects in newer ones.
        let answer = found
            .get("answers")
            .and_then(Value::as_array)
            .and_then(|all| all.first())
            .and_then(|a| a.as_str().map(str::to_owned).or_else(|| text(a, "answer")))
            .or_else(|| {
                let infobox = found.get("infoboxes")?.as_array()?.first()?;
                let content = text(infobox, "content")?;
                Some(match text(infobox, "infobox") {
                    Some(title) => format!("{title}: {content}"),
                    None => content,
                })
            });
        let hits = results(&found, "results", |r| SearchHit {
            title: text(r, "title").unwrap_or_default(),
            url: text(r, "url").unwrap_or_default(),
            snippet: text(r, "content").unwrap_or_default(),
        });
        if hits.is_empty() && answer.is_none() {
            return Err("no results (its engines may be failing; see its Preferences page)".into());
        }
        Ok(Found {
            engine: "SearXNG",
            answer,
            hits: hits.into_iter().take(max).collect(),
        })
    }

    async fn tavily(&self, url: &str, key: &str, query: &str, max: usize) -> Result<Found, String> {
        let body = json!({
            "query": query,
            "max_results": max.min(TAVILY_MAX),
            "search_depth": "basic",
            "include_answer": "basic",
        });
        let response = self
            .http
            .post(url)
            .bearer_auth(key)
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("cannot reach it: {}", error_chain(&e)))?;
        let status = response.status();
        if !status.is_success() {
            return Err(match status.as_u16() {
                401 => "it refused the API key (401)".to_owned(),
                429 => "it is limiting searches right now (429)".to_owned(),
                432..=434 => format!("the plan's limit is used up ({status})"),
                _ => format!("it answered {status}"),
            });
        }
        let found: Value = response
            .json()
            .await
            .map_err(|e| format!("unreadable answer: {e}"))?;
        let text = |v: &Value, key: &str| v.get(key).and_then(Value::as_str).map(str::to_owned);
        Ok(Found {
            engine: "Tavily",
            answer: text(&found, "answer").filter(|a| !a.trim().is_empty()),
            hits: results(&found, "results", |r| SearchHit {
                title: text(r, "title").unwrap_or_default(),
                url: text(r, "url").unwrap_or_default(),
                snippet: text(r, "content").unwrap_or_default(),
            }),
        })
    }

    async fn duckduckgo(&self, query: &str, max: usize) -> Result<Found, String> {
        if let Some(until) = *self
            .duck_rest_until
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            && let Some(left) = until.checked_duration_since(Instant::now())
        {
            return Err(format!(
                "{THROTTLED}; left alone for {} more seconds after its bot check",
                left.as_secs().max(1)
            ));
        }
        let mut url = Url::parse(&self.duckduckgo).map_err(|e| e.to_string())?;
        url.query_pairs_mut().append_pair("q", query);
        let (status, _, _, body) = self.get(url).await?;
        if !status.is_success() {
            return Err(format!("the search page answered {status}"));
        }
        let html = String::from_utf8_lossy(&body);
        let hits = parse_duckduckgo(&html);
        if hits.is_empty() {
            let lower = html.to_ascii_lowercase();
            if lower.contains("anomaly") || lower.contains("captcha") {
                // Its bot check: respected, and DuckDuckGo is left alone for a while.
                *self
                    .duck_rest_until
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) =
                    Some(Instant::now() + DUCK_REST);
                return Err(format!("{THROTTLED} (bot check)"));
            }
            return Err("no results".into());
        }
        Ok(Found {
            engine: "DuckDuckGo",
            answer: None,
            hits: hits.into_iter().take(max).collect(),
        })
    }

    async fn wikipedia(&self, api: &str, query: &str, max: usize) -> Result<Found, String> {
        let mut url = Url::parse(api).map_err(|e| e.to_string())?;
        url.query_pairs_mut()
            .append_pair("action", "query")
            .append_pair("list", "search")
            .append_pair("srsearch", query)
            .append_pair("srlimit", &max.min(20).to_string())
            .append_pair("format", "json")
            .append_pair("formatversion", "2")
            .append_pair("utf8", "1");
        let found = self.get_json(url, Some(WIKIPEDIA_AGENT)).await?;
        let hits = found
            .get("query")
            .map(|q| {
                results(q, "search", |r| {
                    let title = r.get("title").and_then(Value::as_str).unwrap_or_default();
                    let snippet = r.get("snippet").and_then(Value::as_str).unwrap_or_default();
                    SearchHit {
                        title: title.to_owned(),
                        url: format!("https://en.wikipedia.org/wiki/{}", title.replace(' ', "_")),
                        snippet: html_to_text(snippet, None).trim().to_owned(),
                    }
                })
            })
            .unwrap_or_default();
        if hits.is_empty() {
            return Err("no articles matched".into());
        }
        Ok(Found {
            engine: "Wikipedia",
            answer: None,
            hits,
        })
    }

    /// GET and parse JSON; `agent` replaces the browser user agent for this request.
    async fn get_json(&self, url: Url, agent: Option<&str>) -> Result<Value, String> {
        let mut request = self.http.get(url);
        if let Some(agent) = agent {
            request = request.header(reqwest::header::USER_AGENT, agent);
        }
        let response = request
            .send()
            .await
            .map_err(|e| format!("cannot reach it: {}", error_chain(&e)))?;
        let status = response.status();
        if !status.is_success() {
            return Err(format!("it answered {status}"));
        }
        response
            .json()
            .await
            .map_err(|e| format!("unreadable answer: {e}"))
    }
}

/// The text of an Exa or Firecrawl answer, or why there is none.
async fn keyless_body(response: reqwest::Response) -> Result<String, String> {
    let status = response.status();
    if !status.is_success() {
        return Err(match status.as_u16() {
            402 | 429 => format!("its free limit is used up for now ({status})"),
            _ => format!("it answered {status}"),
        });
    }
    response
        .text()
        .await
        .map_err(|e| format!("unreadable answer: {e}"))
}

fn shorten(text: &str) -> String {
    text.trim().chars().take(SNIPPET_CHARS).collect()
}

/// Exa answers in plain text: blocks of `Title:`, `URL:`, other fields, then the page text.
fn exa_hits(text: &str) -> Vec<SearchHit> {
    let lines: Vec<&str> = text.lines().collect();
    let starts: Vec<usize> = (0..lines.len())
        .filter(|&i| {
            lines[i].starts_with("Title:")
                && lines.get(i + 1).is_some_and(|l| l.starts_with("URL:"))
        })
        .collect();
    starts
        .iter()
        .enumerate()
        .map(|(n, &start)| {
            let end = starts.get(n + 1).copied().unwrap_or(lines.len());
            let field = |line: &str, name: &str| line[name.len()..].trim().to_owned();
            let body: Vec<&str> = lines[start + 2..end]
                .iter()
                .copied()
                .filter(|l| {
                    !["Published:", "Author:", "Highlights:", "---"]
                        .iter()
                        .any(|label| l.starts_with(label))
                })
                .collect();
            SearchHit {
                title: field(lines[start], "Title:"),
                url: field(lines[start + 1], "URL:"),
                snippet: shorten(&body.join("\n")),
            }
        })
        .filter(|hit| !hit.url.is_empty())
        .collect()
}

/// The items of the array `key` in `value`, mapped, without ones that have no address.
fn results(value: &Value, key: &str, hit: impl Fn(&Value) -> SearchHit) -> Vec<SearchHit> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(|all| all.iter().map(hit).filter(|h| !h.url.is_empty()).collect())
        .unwrap_or_default()
}

fn format_found(query: &str, found: &Found, failed: &[String]) -> String {
    let mut out = String::new();
    if !failed.is_empty() {
        out.push_str(&format!("(Not answered by: {}.)\n", failed.join("; ")));
    }
    out.push_str(&format!(
        "Search results for \"{query}\" (from {}):\n",
        found.engine
    ));
    if let Some(answer) = &found.answer {
        out.push_str(&format!(
            "\nShort answer (written by the search engine): {}\n",
            answer.trim()
        ));
    }
    if found.hits.is_empty() {
        out.push_str("\nNo results.\n");
    }
    for (n, hit) in found.hits.iter().enumerate() {
        out.push_str(&format!(
            "\n{}. {}\n   {}\n",
            n + 1,
            hit.title.trim(),
            hit.url
        ));
        let snippet = hit.snippet.trim();
        if !snippet.is_empty() {
            out.push_str(&format!("   {snippet}\n"));
        }
    }
    out
}
