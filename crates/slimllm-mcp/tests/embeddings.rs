//! Embeddings tools (Phase 12) against the mock engine, whose vectors are word-based: passages
//! that share words with the question rank first.

use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::service::RunningService;
use rmcp::{ClientHandler, RoleClient, ServiceExt as _};
use serde_json::{Value, json};
use slimllm_core::client::ClientSettings;
use slimllm_core::config::Config;
use slimllm_core::paths::AppPaths;
use slimllm_mcp::{ServerContext, SlimServer};

#[derive(Clone, Default)]
struct Client;

impl ClientHandler for Client {}

struct Setup {
    tmp: tempfile::TempDir,
    client: RunningService<RoleClient, Client>,
}

async fn setup() -> Setup {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(mock_engine::serve_ready(listener, true));
    let tmp = tempfile::tempdir().unwrap();
    let paths = AppPaths::from_roots(tmp.path().join("config"), tmp.path().join("data"), None);
    let server = SlimServer::new(ServerContext {
        config: Config::default(),
        config_path: None,
        paths,
        client: ClientSettings {
            base_url: url,
            api_key: None,
            model: None,
        },
        exe: "slimllm-not-used-here".into(),
    })
    .unwrap();
    let (server_io, client_io) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move {
        let running = server.serve(server_io).await.unwrap();
        let _ = running.waiting().await;
    });
    let client = Client.serve(client_io).await.unwrap();
    Setup { tmp, client }
}

async fn call(setup: &Setup, name: &str, args: Value) -> CallToolResult {
    let mut params = CallToolRequestParams::new(name.to_owned());
    if let Value::Object(args) = args {
        params = params.with_arguments(args);
    }
    setup.client.call_tool(params).await.unwrap()
}

fn data(result: &CallToolResult) -> Value {
    assert_ne!(result.is_error, Some(true), "{result:?}");
    result.structured_content.clone().unwrap_or_default()
}

#[tokio::test]
async fn a_folder_is_indexed_searched_listed_and_deleted() {
    let setup = setup().await;
    let notes = setup.tmp.path().join("notes");
    std::fs::create_dir_all(notes.join("garden")).unwrap();
    std::fs::write(
        notes.join("boat.md"),
        "The boat engine needs new oil before the summer trip.",
    )
    .unwrap();
    std::fs::write(
        notes.join("garden/roses.txt"),
        "Prune the roses in early spring and water the garden beds weekly.",
    )
    .unwrap();
    std::fs::write(
        notes.join("taxes.md"),
        "File the tax return before April; keep the receipts.",
    )
    .unwrap();
    std::fs::write(notes.join("photo.jpg"), [0u8; 8]).unwrap();

    let indexed = data(
        &call(
            &setup,
            "index_folder",
            json!({"folder": notes.display().to_string(), "name": "notes", "model": "mock-embed"}),
        )
        .await,
    );
    assert_eq!(indexed["files"], 3);
    assert_eq!(indexed["passages"], 3);

    let found = data(
        &call(
            &setup,
            "search_index",
            json!({"name": "notes", "query": "when do I prune roses in the garden", "top_k": 2}),
        )
        .await,
    );
    let hits = found["hits"].as_array().unwrap();
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0]["file"], "garden/roses.txt");
    assert!(hits[0]["score"].as_f64().unwrap() > hits[1]["score"].as_f64().unwrap());

    let listed = data(&call(&setup, "list_indexes", json!({})).await);
    assert_eq!(listed["indexes"][0]["name"], "notes");
    assert_eq!(listed["indexes"][0]["model"], "mock-embed");

    data(&call(&setup, "delete_index", json!({"name": "notes"})).await);
    assert!(notes.join("boat.md").is_file(), "the folder is untouched");
    let gone = call(
        &setup,
        "search_index",
        json!({"name": "notes", "query": "x"}),
    )
    .await;
    assert_eq!(gone.is_error, Some(true));
}

#[tokio::test]
async fn embed_text_returns_one_vector_per_text_and_refuses_bad_input() {
    let setup = setup().await;
    let vectors = data(
        &call(
            &setup,
            "embed_text",
            json!({"model": "mock-embed", "texts": ["one", "two"]}),
        )
        .await,
    );
    assert_eq!(vectors["vectors"].as_array().unwrap().len(), 2);
    assert_eq!(
        vectors["vectors"][0].as_array().unwrap().len(),
        mock_engine::embeddings::DIMENSIONS
    );
    let empty = call(&setup, "embed_text", json!({"model": "m", "texts": []})).await;
    assert_eq!(empty.is_error, Some(true));
    let relative = call(
        &setup,
        "index_folder",
        json!({"folder": "notes", "name": "n", "model": "m"}),
    )
    .await;
    assert_eq!(relative.is_error, Some(true));
    let bad_name = call(
        &setup,
        "index_folder",
        json!({"folder": setup.tmp.path().display().to_string(), "name": "../x", "model": "m"}),
    )
    .await;
    assert_eq!(bad_name.is_error, Some(true));
}
