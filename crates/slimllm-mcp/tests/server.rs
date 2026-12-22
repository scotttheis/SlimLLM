//! `slimllm mcp` server tools with an in-process MCP client and the mock engine.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use rmcp::model::{
    CallToolRequestParams, CallToolResult, ClientRequest, ProgressNotificationParam, Request,
};
use rmcp::service::{NotificationContext, PeerRequestOptions, RunningService};
use rmcp::{ClientHandler, RoleClient, ServiceExt as _};
use serde_json::{Value, json};
use slimllm_core::client::ClientSettings;
use slimllm_core::config::Config;
use slimllm_core::paths::AppPaths;
use slimllm_mcp::{ServerContext, SlimServer};

/// Counts progress notifications.
#[derive(Clone, Default)]
struct Client {
    progress: Arc<AtomicUsize>,
}

impl ClientHandler for Client {
    async fn on_progress(
        &self,
        _params: ProgressNotificationParam,
        _context: NotificationContext<RoleClient>,
    ) {
        self.progress.fetch_add(1, Ordering::SeqCst);
    }
}

struct Setup {
    _tmp: tempfile::TempDir,
    url: String,
    client: RunningService<RoleClient, Client>,
    handler: Client,
}

async fn setup(config: Config) -> Setup {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(mock_engine::serve_ready(listener, true));
    let tmp = tempfile::tempdir().unwrap();
    let models = tmp.path().join("models");
    std::fs::create_dir_all(&models).unwrap();
    std::fs::write(models.join("tiny.Q4.gguf"), [0u8; 7]).unwrap();
    let paths = AppPaths::from_roots(
        tmp.path().join("config"),
        tmp.path().join("data"),
        Some(models),
    );
    let server = SlimServer::new(ServerContext {
        config,
        config_path: None,
        paths,
        client: ClientSettings {
            base_url: url.clone(),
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
    let handler = Client::default();
    let client = handler.clone().serve(client_io).await.unwrap();
    Setup {
        _tmp: tmp,
        url,
        client,
        handler,
    }
}

async fn call(setup: &Setup, name: &str, args: Value) -> CallToolResult {
    let mut params = CallToolRequestParams::new(name.to_owned());
    if let Value::Object(args) = args {
        params = params.with_arguments(args);
    }
    setup.client.call_tool(params).await.unwrap()
}

fn text(result: &CallToolResult) -> String {
    result
        .content
        .iter()
        .filter_map(|c| c.as_text().map(|t| t.text.clone()))
        .collect()
}

async fn tool_names(setup: &Setup) -> Vec<String> {
    let mut names: Vec<String> = setup
        .client
        .list_all_tools()
        .await
        .unwrap()
        .into_iter()
        .map(|t| t.name.into_owned())
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn default_tools_answer_like_the_cli() {
    let setup = setup(Config::default()).await;
    let names = tool_names(&setup).await;
    assert_eq!(
        names.len(),
        offered_without_voice() - slimllm_mcp::server::ENGINE_CONTROL_TOOLS.len(),
        "engine-control tools remain opt-in"
    );
    for name in [
        "chat",
        "engine_status",
        "list_models",
        "list_saved_chats",
        "list_system_prompts",
        "doctor",
        "internet_search",
        "list_api_keys",
    ] {
        assert!(names.iter().any(|listed| listed == name), "missing {name}");
    }
    let tools = setup.client.list_all_tools().await.unwrap();
    let list = tools.iter().find(|t| t.name == "list_models").unwrap();
    assert_eq!(
        list.annotations.as_ref().unwrap().read_only_hint,
        Some(true)
    );
    for name in [
        "create_saved_chat",
        "save_saved_chat",
        "rename_saved_chat",
        "delete_saved_chat",
        "send_saved_chat",
        "redo_saved_chat",
        "continue_saved_chat",
        "edit_saved_chat_message",
        "remove_saved_chat_turn",
        "save_system_prompt",
        "delete_system_prompt",
        "list_api_keys",
        "create_api_key",
        "revoke_api_key",
    ] {
        let tool = tools.iter().find(|tool| tool.name == name).unwrap();
        // A state-changing tool must not claim to be read-only, so hosts ask before running
        // it. Whether it also deletes or overwrites (destructiveHint) is checked per tool
        // against the case table in tests/contract.rs (task 14.1).
        if name != "list_api_keys" {
            assert_eq!(
                tool.annotations.as_ref().unwrap().read_only_hint,
                Some(false),
                "{name} must request approval as a state-changing tool"
            );
        }
    }

    // The engine is not running here: files on disk, like `slimllm models --json`.
    let result = call(&setup, "list_models", json!({})).await;
    let list = result.structured_content.unwrap();
    assert_eq!(list["engine_running"], false);
    assert_eq!(list["models"][0]["id"], "tiny.Q4");
    let result = call(&setup, "engine_status", json!({})).await;
    assert_eq!(result.structured_content.unwrap()["running"], false);

    // chat: auto model, answer text plus model and usage.
    let result = call(&setup, "chat", json!({"prompt": "hi"})).await;
    assert_eq!(result.is_error, Some(false));
    assert_eq!(text(&result), "Hello from mock engine.");
    let details = result.structured_content.unwrap();
    assert_eq!(details["model"], "mock-model");
    assert!(details["usage"]["total_tokens"].is_number(), "{details}");

    // A saved system prompt by name, and explicit sampler values.
    let result = call(
        &setup,
        "chat",
        json!({"prompt": "COUNT", "system": "assistant"}),
    )
    .await;
    assert_eq!(text(&result), "messages: 2");
    let result = call(
        &setup,
        "chat",
        json!({"prompt": "PARAMS", "temperature": 0.2, "max_tokens": 9, "model": "mock-model-2"}),
    )
    .await;
    let params: Value = serde_json::from_str(&text(&result)).unwrap();
    assert_eq!(params, json!({"temperature": 0.2, "max_tokens": 9}));

    // Mistakes are tool errors the model can read.
    let result = call(&setup, "chat", json!({"system": "x"})).await;
    assert_eq!(result.is_error, Some(true));
    assert!(text(&result).contains("`prompt` or `messages`"));
}

#[tokio::test]
async fn chat_reports_progress_and_cancel_stops_the_request() {
    let setup = setup(Config::default()).await;
    let request = ClientRequest::CallToolRequest(Request::new(
        CallToolRequestParams::new("chat").with_arguments(
            json!({"prompt": "LONG", "model": "mock-model"})
                .as_object()
                .unwrap()
                .clone(),
        ),
    ));
    let handle = setup
        .client
        .send_cancellable_request(request, PeerRequestOptions::no_options())
        .await
        .unwrap();
    // Waits for two progress notes (one a second) instead of a fixed 2.5 s against a 5 s
    // answer: under load the call started late and the cancel could arrive after the
    // answer had ended (15.3). LONG streams for 20 s.
    let deadline = std::time::Instant::now() + Duration::from_secs(15);
    while setup.handler.progress.load(Ordering::SeqCst) < 2 {
        assert!(
            std::time::Instant::now() < deadline,
            "progress while waiting"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    handle.cancel(Some("test".into())).await.unwrap();

    // The mock counts the dropped HTTP request.
    let stats = || async {
        let body = reqwest_get(&format!("{}/mock/stats", setup.url)).await;
        serde_json::from_str::<Value>(&body).unwrap()["cancelled"]
            .as_u64()
            .unwrap()
    };
    let mut cancelled = 0;
    for _ in 0..50 {
        cancelled = stats().await;
        if cancelled > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(cancelled, 1);
}

/// Plain HTTP GET without another client crate.
async fn reqwest_get(url: &str) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let address = url.trim_start_matches("http://");
    let (host, path) = address.split_once('/').unwrap();
    let mut stream = tokio::net::TcpStream::connect(host).await.unwrap();
    let request = format!("GET /{path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).await.unwrap();
    raw.split_once("\r\n\r\n").unwrap().1.to_owned()
}

#[tokio::test]
async fn engine_control_is_opt_in_and_tools_can_be_limited() {
    let mut config = Config::default();
    config.mcp_server.allow_engine_control = true;
    let setup = setup(config).await;
    assert_eq!(tool_names(&setup).await.len(), offered_without_voice());
    let tools = setup.client.list_all_tools().await.unwrap();
    let stop = tools.iter().find(|t| t.name == "stop_engine").unwrap();
    assert_eq!(
        stop.annotations.as_ref().unwrap().destructive_hint,
        Some(true)
    );

    // 14.5: load_model waits until the router shows the model loaded (agents gave up while
    // it still loaded); wait_seconds 0 answers at once as before.
    let result = call(&setup, "load_model", json!({"model": "mock-model-2"})).await;
    assert_eq!(text(&result), "Loaded mock-model-2; it is ready.");
    let result = call(
        &setup,
        "load_model",
        json!({"model": "mock-model", "wait_seconds": 0}),
    )
    .await;
    assert_eq!(text(&result), "Loading mock-model.");
    let result = call(&setup, "unload_model", json!({"model": "mock-model-2"})).await;
    assert_eq!(result.is_error, Some(false), "{}", text(&result));
    let result = call(&setup, "load_model", json!({"model": "nope"})).await;
    assert_eq!(result.is_error, Some(true));
    assert!(text(&result).contains("400"), "{}", text(&result));

    let mut config = Config::default();
    config.mcp_server.enabled_tools = Some(vec!["chat".into(), "stop_engine".into()]);
    // stop_engine is listed but engine control is off, so only chat remains.
    let limited = setup_names(config).await;
    assert_eq!(limited, ["chat"]);

    let mut config = Config::default();
    config.mcp_server.enabled_tools = Some(vec!["chats".into()]);
    let error = SlimServer::new(ServerContext {
        config,
        config_path: None,
        paths: AppPaths::from_roots(".".into(), ".".into(), None),
        client: ClientSettings {
            base_url: "http://127.0.0.1:1".into(),
            api_key: None,
            model: None,
        },
        exe: "x".into(),
    })
    .err()
    .unwrap();
    assert!(
        error.to_string().contains("unknown tool 'chats'"),
        "{error}"
    );
}

async fn setup_names(config: Config) -> Vec<String> {
    let setup = setup(config).await;
    tool_names(&setup).await
}

#[test]
fn misspelled_remote_grant_is_refused_but_configured_tools_pass() {
    let build = |tools: Vec<&str>| {
        let mut config = Config::default();
        config.mcp_server.grants = [(
            "game-pc".to_owned(),
            tools.into_iter().map(str::to_owned).collect(),
        )]
        .into();
        SlimServer::new(ServerContext {
            config,
            config_path: None,
            paths: AppPaths::from_roots(".".into(), ".".into(), None),
            client: ClientSettings {
                base_url: "http://127.0.0.1:1".into(),
                api_key: None,
                model: None,
            },
            exe: "x".into(),
        })
    };
    let error = build(vec!["chat", "list_model"]).err().unwrap();
    assert!(
        error.to_string().contains("unknown tool 'list_model'"),
        "{error}"
    );
    assert!(build(vec!["chat", "files__read_file"]).is_ok());
}

/// Every tool a server built without `with_voice` offers (Voice tools need it, task 10.5).
fn offered_without_voice() -> usize {
    let voice = if cfg!(feature = "voice") {
        slimllm_mcp::server::VOICE_TOOLS.len()
    } else {
        0
    };
    slimllm_mcp::server::ALL_TOOLS.len() - voice
}

#[tokio::test]
async fn open_cli_is_opt_in_and_refuses_a_model_name_the_terminal_would_misread() {
    let mut config = Config::default();
    config.mcp_server.allow_engine_control = true;
    config.client.work_dir = Some(std::env::temp_dir());
    let setup = setup(config).await;
    let result = call(&setup, "open_cli", json!({"model": "a&calc"})).await;
    assert_eq!(result.is_error, Some(true));
    assert!(text(&result).contains("misread"), "{}", text(&result));
}

#[tokio::test]
async fn chat_tools_choose_rename_and_ask_the_window_to_switch() {
    let mut config = Config::default();
    config.mcp_server.allow_engine_control = true;
    let setup = setup(config).await;
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("AGENTS.md");
    std::fs::write(&file, "Say pear.").unwrap();

    let result = call(&setup, "set_chat_tools", json!({"md": true})).await;
    assert!(
        text(&result).contains("No agents file"),
        "{}",
        text(&result)
    );
    let missing = folder.path().join("nothing.md");
    let result = call(&setup, "set_chat_tools", json!({"agents_file": missing})).await;
    assert!(text(&result).contains("not there"), "{}", text(&result));

    let args = json!({"agents_file": file, "assistant_name": "Jarvis", "md": true});
    let result = call(&setup, "set_chat_tools", args).await;
    assert_ne!(result.is_error, Some(true), "{}", text(&result));
    let result = call(&setup, "chat_tools", json!({})).await;
    assert!(text(&result).contains("AGENTS.md") && text(&result).contains("Jarvis"));

    let result = call(
        &setup,
        "set_chat_tools",
        json!({"forget_agents_file": true}),
    )
    .await;
    assert!(text(&result).contains("none chosen"), "{}", text(&result));
}
