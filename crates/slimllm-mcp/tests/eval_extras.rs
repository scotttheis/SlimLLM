//! Task 14.2 part (e): embeddings, internet, the user's configured MCP servers and `open_cli`,
//! table-driven from `tests/eval/cases.rs`. Nothing here reaches the Internet: a local web
//! server stands in for SearXNG and a web page, and `mock-mcp` is the configured server.
//! `open_cli` would open a real terminal window, so it is given a starting folder that does
//! not exist: the tool runs and refuses with a clear error (opening a window is 14.4's).

mod eval;

use std::path::Path;
use std::time::{Duration, Instant};

use axum::Router;
use axum::routing::get;
use rmcp::model::{ClientRequest, Request};
use rmcp::service::PeerRequestOptions;
use serde_json::{Value, json};
use slimllm_core::config::Config;
use slimllm_core::mcp_config::{McpServerEntry, McpTransport};

use eval::calls::{call, everything, example_with, part, request, still_answers};
use eval::cases::Area;
use eval::server::{EvalServer, start_custom};

fn mock_entry() -> McpServerEntry {
    McpServerEntry {
        name: "mock".into(),
        transport: McpTransport::Stdio,
        command: Some(mock_engine::binaries::mock_mcp().display().to_string()),
        args: Vec::new(),
        env: Default::default(),
        cwd: None,
        url: None,
        headers: Default::default(),
        enabled: true,
        tools_allow: None,
        tools_deny: Vec::new(),
        // Rule 16: only listed tools run without the user; `add` is left out on purpose.
        auto_approve: vec!["echo".into()],
        timeout_secs: 20,
        sampling: false,
        elicitation: true,
        roots: Vec::new(),
        log_level: None,
        protocol: Default::default(),
    }
}

/// A SearXNG-style search answer and an "Example Domain" page on this computer.
async fn local_web() -> String {
    let app = Router::new()
        .route(
            "/search",
            get(|| async {
                axum::Json(json!({"results": [{"title": "SlimLLM eval",
                    "url": "http://slimllm.test/eval", "content": "A local search result."}]}))
            }),
        )
        .route(
            "/page",
            get(|| async {
                axum::response::Html(
                    "<html><head><title>Example Domain</title></head>\
                     <body><h1>Example Domain</h1><p>For tests.</p></body></html>",
                )
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });
    url
}

async fn start() -> (EvalServer, String) {
    let web = local_web().await;
    let search = web.clone();
    let server = start_custom(everything(true), move |config: &mut Config, tmp: &Path| {
        config.client.searxng_url = Some(search);
        config.client.free_search = Some(false);
        config.client.work_dir = Some(tmp.join("no-such-folder"));
        config.mcp.push(mock_entry());
    })
    .await;
    let notes = server._tmp.path().join("notes");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::write(notes.join("pets.md"), "My cat and my dog are good pets.").unwrap();
    std::fs::write(notes.join("boat.txt"), "The boat engine needs oil.").unwrap();
    (server, web)
}

#[tokio::test]
async fn part_e_extras_answer_correctly() {
    if std::env::var_os("SLIMLLM_SEARXNG").is_some() {
        println!("note: SLIMLLM_SEARXNG is set and overrides the local search server");
    }
    let (server, web) = start().await;
    let page = format!("{web}/page");
    let mut problems = Vec::new();
    for case in part(Area::Extras) {
        let mut args = example_with(&case, &server, &[]);
        if case.tool == "internet_fetch" {
            args["url"] = json!(page);
        }
        let reply = call(&server, case.tool, args).await;
        let text = reply.text();
        let short: String = text.chars().take(300).collect();
        // These would open a window, a browser or act in the desktop app: here each is
        // refused, and says why.
        let refusal = match case.tool {
            "open_cli" => Some("does not exist"),
            "open_link" => Some("No web page"),
            "set_install_folder" => Some("full path"),
            "answer_popup" | "stop_window" => Some("No SlimLLM window"),
            _ => None,
        };
        if let Some(refusal) = refusal {
            if !(reply.failed() && text.contains(refusal)) {
                problems.push(format!("{}: expected {refusal:?}: {short}", case.tool));
            }
            continue;
        }
        if reply.failed() {
            problems.push(format!("{}: failed: {short}", case.tool));
        }
        for want in case.expect {
            if !text.contains(want) {
                problems.push(format!("{}: no {want:?} in: {short}", case.tool));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    // delete_index ran last: the index is gone.
    let listed = call(&server, "list_indexes", json!({})).await.text();
    assert!(!listed.contains("notes"), "{listed}");
    still_answers(&server).await;
}

/// Nothing found and refused input for the part (e) tools.
#[tokio::test]
async fn part_e_nothing_found_is_reported() {
    let (server, _web) = start().await;
    let tmp = server._tmp.path().display().to_string().replace('\\', "/");
    let cases = [
        (
            "search_index",
            json!({"name": "nothing", "query": "x"}),
            "nothing",
        ),
        ("delete_index", json!({"name": "nothing"}), "nothing"),
        (
            "index_folder",
            json!({"name": "n", "folder": format!("{tmp}/missing"), "model": "embed"}),
            "missing",
        ),
        (
            "call_configured_mcp_tool",
            json!({"server": "nobody", "tool": "echo"}),
            "nobody",
        ),
        (
            "call_configured_mcp_tool",
            json!({"server": "mock", "tool": "no_such_tool"}),
            "no_such_tool",
        ),
        (
            "read_configured_resource",
            json!({"server": "mock", "uri": "mock://nothing"}),
            "nothing",
        ),
        (
            "get_configured_prompt",
            json!({"server": "mock", "name": "no_prompt"}),
            "Unknown prompt",
        ),
        ("open_cli", json!({"model": "a&b"}), ""),
        (
            "call_configured_mcp_tool",
            json!({"server": "mock", "tool": "add", "arguments": {"a": 1, "b": 2}}),
            "auto_approve",
        ),
    ];
    let mut problems = Vec::new();
    for (tool, args, name) in cases {
        let reply = call(&server, tool, args).await;
        if !(reply.failed() && reply.text().contains(name)) {
            problems.push(format!("{tool} ({name}): {}", reply.text()));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    still_answers(&server).await;
}

async fn stat(url: &str, name: &str) -> u64 {
    eval::server::engine_stats_at(url).await[name]
        .as_u64()
        .unwrap()
}

async fn wait_for(what: &str, url: &str, name: &str, at_least: u64) {
    let started = Instant::now();
    while stat(url, name).await < at_least {
        assert!(
            started.elapsed() < Duration::from_secs(15),
            "gave up waiting for {what}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Cancelling `index_folder` stops the embedding request and saves no index.
#[tokio::test]
async fn part_e_cancel_stops_index_folder() {
    let (server, _web) = start().await;
    let url = server.engine_url.clone().unwrap();
    let slow = server._tmp.path().join("slow");
    std::fs::create_dir_all(&slow).unwrap();
    let word = mock_engine::embeddings::SLOW_WORD;
    std::fs::write(slow.join("a.md"), format!("{word} takes a long time.")).unwrap();
    let args = json!({"name": "slow", "folder": slow.display().to_string(), "model": "embed"});
    let handle = server
        .client
        .send_cancellable_request(
            ClientRequest::CallToolRequest(Request::new(request("index_folder", args))),
            PeerRequestOptions::no_options(),
        )
        .await
        .unwrap();
    wait_for("the embedding request", &url, "started", 1).await;
    handle.cancel(Some("eval".into())).await.unwrap();
    wait_for("the engine to see the cancel", &url, "cancelled", 1).await;
    let listed: Value = call(&server, "list_indexes", json!({})).await.data();
    assert!(
        !listed.to_string().contains("slow"),
        "a cancelled index was saved: {listed}"
    );
    still_answers(&server).await;
}

/// Engine down: the embedding tools fail with a readable error, in time.
#[tokio::test]
async fn part_e_embedding_tools_with_the_engine_down() {
    let server = eval::server::start_with(everything(false)).await;
    let notes = server._tmp.path().join("notes");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::write(notes.join("a.md"), "Some notes.").unwrap();
    for case in part(Area::Extras) {
        if !case.needs.contains(&eval::cases::Need::Engine) {
            continue;
        }
        let reply = call(&server, case.tool, example_with(&case, &server, &[])).await;
        assert!(reply.failed(), "{}: worked without an engine", case.tool);
        assert!(
            !reply.text().trim().is_empty(),
            "{}: no reason given",
            case.tool
        );
    }
    still_answers(&server).await;
}
