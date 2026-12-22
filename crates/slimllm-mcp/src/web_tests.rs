use axum::Router;
use axum::http::header;
use axum::response::IntoResponse;
use axum::routing::get;
use serde_json::json;

use super::*;
use crate::web_text::{decode_entities, parse_duckduckgo, percent_decode};

/// Two results and one ad, in DuckDuckGo's HTML layout (shape seen 2026-11-11).
const RESULTS: &str = r#"<html><body>
<div class="result results_links result--ad"><a rel="nofollow" class="result__a" href="https://duckduckgo.com/y.js?ad_domain=x">Ad</a></div>
<div class="result"><h2 class="result__title"><a rel="nofollow" class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Frust%2Dlang.org%2F&amp;rut=abc"><b>Rust</b> Programming Language</a></h2>
<a class="result__snippet" href="//duckduckgo.com/l/?uddg=x"><b>Rust</b> is fast &amp; reliable.</a></div>
<div class="result"><h2><a rel="nofollow" class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fen.wikipedia.org%2Fwiki%2FRust_(programming_language)&amp;rut=def">Rust (programming language) - Wikipedia</a></h2>
<a class="result__snippet" href="//x">A general-purpose language.</a></div>
</body></html>"#;

const PAGE: &str = r##"<!DOCTYPE html><html><head><title>Test &amp; Page</title>
<style>body { color: red }</style><script>alert("no")</script></head>
<body><nav><a href="/about">About us</a> <a href="#top">Top</a></nav>
<h1>Hello</h1><p>First   paragraph with <b>bold</b> text.</p>
<!-- a comment <p>hidden</p> -->
<ul><li>One</li><li>Two &lt;3</li></ul>
<p>Read <a href="https://example.org/more">more here</a>.</p></body></html>"##;

#[test]
fn duckduckgo_results_without_ads() {
    let hits = parse_duckduckgo(RESULTS);
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert_eq!(hits[0].url, "https://rust-lang.org/");
    assert_eq!(hits[0].title, "Rust Programming Language");
    assert_eq!(hits[0].snippet, "Rust is fast & reliable.");
    assert_eq!(
        hits[1].url,
        "https://en.wikipedia.org/wiki/Rust_(programming_language)"
    );
}

#[test]
fn html_becomes_readable_text() {
    let base = Url::parse("https://site.test/dir/page").unwrap();
    assert_eq!(html_title(PAGE).as_deref(), Some("Test & Page"));
    let text = html_to_text(PAGE, Some(&base));
    assert!(
        text.contains("[About us](https://site.test/about)"),
        "{text}"
    );
    assert!(text.contains("# Hello"), "{text}");
    assert!(text.contains("First paragraph with bold text."), "{text}");
    assert!(text.contains("- One\n- Two <3"), "{text}");
    assert!(
        text.contains("[more here](https://example.org/more)"),
        "{text}"
    );
    // Anchors keep their text but no link; scripts, styles, comments and the head are gone.
    assert!(text.contains("Top") && !text.contains("#top"), "{text}");
    for gone in ["alert", "color: red", "hidden", "Test & Page"] {
        assert!(!text.contains(gone), "{gone} in {text}");
    }
}

#[test]
fn entities_and_percent_coding() {
    assert_eq!(
        decode_entities("a &amp; b &#65;&#x42; &bogus; &"),
        "a & b AB &bogus; &"
    );
    assert_eq!(percent_decode("a%20b+c%2Fd%zz%4"), "a b c/d%zz%4");
    assert_eq!(percent_decode("caf%C3%A9"), "café");
}

#[test]
fn long_pages_come_in_parts() {
    let text = "abcdefghij";
    let first = page_part(text, 0, 4);
    assert!(first.contains("Characters 0-4 of 10\n\nabcd"), "{first}");
    assert!(first.contains("start=4"), "{first}");
    let last = page_part(text, 8, 4);
    assert!(last.ends_with("ij"), "{last}");
    assert!(page_part(text, 0, 100).trim() == text);
    assert!(page_part(text, 20, 4).contains("nothing after 20"));
}

async fn site() -> String {
    let app = Router::new()
        .route(
            "/html/",
            get(|| async { ([(header::CONTENT_TYPE, "text/html")], RESULTS) }),
        )
        .route(
            "/page",
            get(|| async { ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], PAGE) }),
        )
        .route(
            "/data.json",
            get(|| async { ([(header::CONTENT_TYPE, "application/json")], r#"{"a":1}"#) }),
        )
        .route(
            "/img.png",
            get(|| async {
                ([(header::CONTENT_TYPE, "image/png")], vec![0u8; 16]).into_response()
            }),
        )
        .route(
            "/moved",
            get(|| async { axum::response::Redirect::temporary("/page") }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    url
}

fn args(value: serde_json::Value) -> JsonObject {
    value.as_object().unwrap().clone()
}

#[tokio::test]
async fn search_and_fetch_against_a_local_site() {
    let url = site().await;
    let web = WebTools::with_search_url(&format!("{url}/html/")).unwrap();

    let found = web
        .call(SEARCH, &args(json!({"query": "rust", "max_results": 1})))
        .await
        .unwrap();
    assert!(
        found.contains("1. Rust Programming Language\n   https://rust-lang.org/"),
        "{found}"
    );
    assert!(!found.contains("Wikipedia"), "max_results ignored: {found}");

    // Redirects are followed and links resolve against the final address.
    let page = web
        .call(FETCH, &args(json!({"url": format!("{url}/moved")})))
        .await
        .unwrap();
    assert!(page.contains(&format!("URL: {url}/page")), "{page}");
    assert!(page.contains("Title: Test & Page"), "{page}");
    assert!(page.contains(&format!("[About us]({url}/about)")), "{page}");

    let json = web
        .call(FETCH, &args(json!({"url": format!("{url}/data.json")})))
        .await
        .unwrap();
    assert!(json.ends_with(r#"{"a":1}"#), "{json}");

    let image = web
        .call(FETCH, &args(json!({"url": format!("{url}/img.png")})))
        .await;
    assert!(image.unwrap_err().contains("image/png"));
    let bad = web
        .call(FETCH, &args(json!({"url": "ftp://x.test/a"})))
        .await;
    assert!(bad.unwrap_err().contains("http"));
    let missing = web.call(SEARCH, &args(json!({}))).await;
    assert!(missing.unwrap_err().contains("query"));
}

/// Stand-ins for every engine, in their JSON shapes (checked 2026-11-11): SearXNG at
/// `/searx` (JSON on) and `/locked` (JSON off: 403), Tavily at `/tavily` (only `good-key`),
/// DuckDuckGo at `/html/` and with its bot check at `/bot/`, Wikipedia at `/w/api.php`.
/// The count is how often the bot-check page was asked.
async fn engines() -> (String, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use axum::extract::Query;
    use axum::http::{HeaderMap, StatusCode};
    use axum::routing::post;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let bot_hits = std::sync::Arc::new(AtomicUsize::new(0));
    let counted = bot_hits.clone();
    let app = Router::new()
        .route(
            "/searx/search",
            get(|Query(q): Query<HashMap<String, String>>| async move {
                assert_eq!(q.get("format").map(String::as_str), Some("json"));
                axum::Json(json!({
                    "query": q["q"],
                    "answers": [{"answer": "Rust 1.91 is the newest release."}],
                    "results": [{"title": "Rust Blog", "url": "https://blog.rust-lang.org/",
                                 "content": "Announcing Rust.", "engine": "brave"}]
                }))
            }),
        )
        .route("/locked/search", get(|| async { StatusCode::FORBIDDEN }))
        .route(
            "/tavily",
            post(|headers: HeaderMap, body: String| async move {
                let auth = headers
                    .get(header::AUTHORIZATION)
                    .and_then(|v| v.to_str().ok());
                if auth != Some("Bearer good-key") {
                    return (StatusCode::UNAUTHORIZED, String::new());
                }
                let sent: serde_json::Value = serde_json::from_str(&body).unwrap();
                assert_eq!(sent["search_depth"], "basic");
                let found = json!({
                    "query": sent["query"],
                    "answer": "Rust is a systems language.",
                    "results": [{"title": "Rust", "url": "https://rust-lang.org/",
                                 "content": "Fast and reliable.", "score": 0.9}]
                });
                (StatusCode::OK, found.to_string())
            }),
        )
        .route(
            "/html/",
            get(|| async { ([(header::CONTENT_TYPE, "text/html")], RESULTS) }),
        )
        .route(
            "/bot/",
            get(move || {
                counted.fetch_add(1, Ordering::SeqCst);
                async { ([(header::CONTENT_TYPE, "text/html")], "<p>anomaly</p>") }
            }),
        )
        .route(
            "/w/api.php",
            get(|headers: HeaderMap| async move {
                let agent = headers[header::USER_AGENT].to_str().unwrap().to_owned();
                assert!(agent.starts_with("SlimLLM/"), "{agent}");
                axum::Json(
                    json!({"query": {"search": [{"title": "Rust (programming language)",
                    "snippet": "<span class=\"searchmatch\">Rust</span> is a language"}]}}),
                )
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, bot_hits)
}

#[tokio::test]
async fn the_search_chain_goes_down_the_list() {
    use std::sync::atomic::Ordering;
    let (url, bot_hits) = engines().await;
    let query = args(json!({"query": "rust"}));
    let ddg = |path: &str| WebTools::with_search_url(&format!("{url}{path}")).unwrap();

    // 1. SearXNG first, with its answer.
    let web = ddg("/html/")
        .with_searxng(&format!("{url}/searx/"))
        .with_tavily_url(&format!("{url}/tavily"), "good-key".into());
    assert_eq!(web.engines(), ["SearXNG", "Tavily", "DuckDuckGo"]);
    let found = web.call(SEARCH, &query).await.unwrap();
    assert!(found.contains("(from SearXNG)"), "{found}");
    assert!(
        found.contains("Short answer (written by the search engine): Rust 1.91"),
        "{found}"
    );
    assert!(
        found.contains("1. Rust Blog\n   https://blog.rust-lang.org/\n   Announcing Rust."),
        "{found}"
    );

    // 2. SearXNG with JSON off -> Tavily, and the model hears how to fix SearXNG.
    let web = ddg("/html/")
        .with_searxng(&format!("{url}/locked"))
        .with_tavily_url(&format!("{url}/tavily"), "good-key".into());
    let found = web.call(SEARCH, &query).await.unwrap();
    assert!(found.contains("(from Tavily)"), "{found}");
    assert!(found.contains("settings.yml"), "{found}");
    assert!(found.contains("Rust is a systems language."), "{found}");

    // 3. Bad Tavily key and DuckDuckGo's bot check -> Wikipedia; DuckDuckGo is then left
    //    alone (not asked again on the next search).
    let web = ddg("/bot/")
        .with_tavily_url(&format!("{url}/tavily"), "bad-key".into())
        .with_wikipedia_url(&format!("{url}/w/api.php"));
    let found = web.call(SEARCH, &query).await.unwrap();
    assert!(found.contains("(from Wikipedia)"), "{found}");
    assert!(found.contains("refused the API key"), "{found}");
    assert!(
        found.contains(
            "https://en.wikipedia.org/wiki/Rust_(programming_language)\n   Rust is a language"
        ),
        "{found}"
    );
    let again = web.call(SEARCH, &query).await.unwrap();
    assert!(again.contains("left alone for"), "{again}");
    assert_eq!(bot_hits.load(Ordering::SeqCst), 1);

    // 4. Nothing answers -> one clear error the tool loop recognises.
    let web = ddg("/bot/");
    let error = web.call(SEARCH, &query).await.unwrap_err();
    assert!(error.starts_with(SEARCH_DOWN), "{error}");
}

#[test]
fn tavily_key_from_file() {
    if std::env::var_os("TAVILY_API_KEY").is_some() {
        return; // the variable wins; nothing to check about the file here
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("tavily_key.txt");
    assert_eq!(tavily_key(Some(&file)), None, "no file");
    std::fs::write(&file, "# my key\n\n  tvly-abc  \n").unwrap();
    assert_eq!(tavily_key(Some(&file)).as_deref(), Some("tvly-abc"));
    std::fs::write(&file, "# only a comment\n").unwrap();
    assert_eq!(tavily_key(Some(&file)), None);
}

/// The real internet (DuckDuckGo and an HTTPS page). Not part of the normal checks:
/// `cargo test -p slimllm-mcp --lib live_internet -- --ignored --nocapture`.
#[tokio::test]
#[ignore = "needs the internet"]
async fn live_internet() {
    let web = WebTools::new().unwrap();
    let found = web
        .call(
            SEARCH,
            &args(json!({"query": "rust programming language", "max_results": 3})),
        )
        .await;
    match found {
        Ok(found) => {
            println!("{found}");
            assert!(
                found.contains("1. ") && found.contains("https://"),
                "{found}"
            );
        }
        // Several runs in a row trip DuckDuckGo's limit; that is not a bug here.
        Err(error) => assert!(error.starts_with(SEARCH_DOWN), "{error}"),
    }
    let page = web
        .call(
            FETCH,
            &args(json!({"url": "https://www.rust-lang.org/", "max_chars": 1500})),
        )
        .await
        .unwrap();
    println!("{page}");
    assert!(
        page.contains("Status: 200") && page.contains("Rust"),
        "{page}"
    );
}

/// Exa and Firecrawl stand-ins: `/exa` answers as a server-sent event, `/full` is out of
/// free searches.
async fn keyless() -> String {
    use axum::http::StatusCode;
    use axum::routing::post;
    let exa = format!(
        "event: message\ndata: {}\n\n",
        json!({"jsonrpc": "2.0", "id": 1, "result": {"content": [{"type": "text", "text":
            "Title: First\nURL: https://one.test/\nPublished: N/A\nHighlights:\nSunny today.\n\n---\n\nTitle: Second\nURL: https://two.test/\nHighlights:\nCold."}]}})
    );
    let app = Router::new()
        .route("/exa", post(move || async move { exa }))
        .route(
            "/firecrawl",
            post(|| async {
                json!({"success": true, "data": {"web": [
                    {"url": "https://three.test/", "title": "Third", "description": "x".repeat(5000)}
                ]}})
                .to_string()
            }),
        )
        .route("/full", post(|| async { StatusCode::TOO_MANY_REQUESTS }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    url
}

#[tokio::test]
async fn exa_first_then_firecrawl_then_the_rest() {
    let url = keyless().await;
    let query = args(json!({"query": "weather"}));
    let web = |exa: &str, firecrawl: &str| {
        WebTools::with_search_url(&format!("{}/html/", url))
            .unwrap()
            .with_exa_url(&format!("{url}/{exa}"))
            .with_firecrawl_url(&format!("{url}/{firecrawl}"))
    };
    assert_eq!(
        web("exa", "firecrawl").engines(),
        ["Exa", "Firecrawl", "DuckDuckGo"]
    );
    let found = web("exa", "firecrawl").call(SEARCH, &query).await.unwrap();
    assert!(found.contains("(from Exa)"), "{found}");
    assert!(
        found.contains("https://one.test/") && found.contains("Sunny today."),
        "{found}"
    );
    assert!(found.contains("2. Second"), "{found}");

    let found = web("full", "firecrawl").call(SEARCH, &query).await.unwrap();
    assert!(found.contains("(from Firecrawl)"), "{found}");
    assert!(found.contains("Exa: its free limit is used up"), "{found}");
    assert!(found.len() < 1500, "long page text is cut");

    let error = web("full", "full").call(SEARCH, &query).await.unwrap_err();
    assert!(
        error.contains("Exa:") && error.contains("Firecrawl:") && error.contains("DuckDuckGo:"),
        "{error}"
    );
}
