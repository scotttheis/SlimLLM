//! `McpManager` with `mock-mcp` servers: start, failures, namespacing, crash restart,
//! list changes, timeouts, HTTP with an `${ENV_VAR}` header, and shutdown.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use slimllm_core::client::ClientSettings;
use slimllm_core::config::Config;
use slimllm_core::engine::process::is_alive;
use slimllm_core::mcp_config::{McpServerEntry, McpTransport};
use slimllm_core::paths::AppPaths;
use slimllm_mcp::client::{CallError, McpEvent, McpManager, ServerStatus};
use slimllm_mcp::{ServerContext, SlimServer};
use tokio::sync::mpsc::UnboundedReceiver;

fn stdio(name: &str, args: &[&str]) -> McpServerEntry {
    McpServerEntry {
        name: name.into(),
        transport: McpTransport::Stdio,
        command: Some(mock_engine::binaries::mock_mcp().display().to_string()),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
        env: Default::default(),
        cwd: None,
        url: None,
        headers: Default::default(),
        enabled: true,
        tools_allow: None,
        tools_deny: Vec::new(),
        auto_approve: Vec::new(),
        timeout_secs: 20,
        sampling: false,
        elicitation: true,
        roots: Vec::new(),
        log_level: None,
        protocol: Default::default(),
    }
}

fn text(result: &rmcp::model::CallToolResult) -> String {
    result
        .content
        .iter()
        .filter_map(|c| c.as_text().map(|t| t.text.clone()))
        .collect()
}

async fn status(manager: &McpManager, name: &str) -> ServerStatus {
    let servers = manager.servers().await;
    servers.into_iter().find(|s| s.name == name).unwrap().status
}

/// Waits for an event matching `want` (10 s at most).
async fn wait_event(events: &mut UnboundedReceiver<McpEvent>, want: impl Fn(&McpEvent) -> bool) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    loop {
        let event = tokio::time::timeout_at(deadline, events.recv())
            .await
            .expect("event in time")
            .expect("channel open");
        if want(&event) {
            return;
        }
    }
}

fn pid_in_log(path: &Path) -> u32 {
    let log = std::fs::read_to_string(path).unwrap();
    let line = log
        .lines()
        .find(|l| l.starts_with("mock-mcp: pid "))
        .unwrap();
    line["mock-mcp: pid ".len()..].trim().parse().unwrap()
}

#[tokio::test]
async fn broken_servers_never_block_the_others() {
    let tmp = tempfile::tempdir().unwrap();
    let mut ok = stdio("ok", &[]);
    ok.tools_deny = vec!["fail".into()];
    let mut missing = stdio("missing", &[]);
    missing.command = Some("slimllm-no-such-program-xyz".into());
    let mut off = stdio("off", &[]);
    off.enabled = false;
    let entries = [ok, stdio("broken", &["--fail-start"]), missing, off];
    let (manager, _events) =
        McpManager::start(&entries, tmp.path().to_path_buf(), Default::default()).await;

    assert_eq!(status(&manager, "ok").await, ServerStatus::Ready);
    assert_eq!(status(&manager, "off").await, ServerStatus::Disabled);
    for name in ["broken", "missing"] {
        assert!(
            matches!(status(&manager, name).await, ServerStatus::Failed(_)),
            "{name}"
        );
    }
    let ServerStatus::Failed(why) = status(&manager, "missing").await else {
        unreachable!()
    };
    assert!(why.contains("slimllm-no-such-program-xyz"), "{why}");
    // stderr of a server goes to its log file.
    let broken_log = std::fs::read_to_string(tmp.path().join("mcp-broken.log")).unwrap();
    assert!(
        broken_log.contains("failing at start on purpose"),
        "{broken_log}"
    );

    let names: Vec<String> = manager.tools().await.into_iter().map(|(n, _)| n).collect();
    assert_eq!(names, ["ok__echo", "ok__add", "ok__slow"]);
    let args = json!({"a": 2, "b": 3}).as_object().cloned();
    let result = manager.call_tool("ok__add", args).await.unwrap();
    assert_eq!(text(&result), "5");
    assert!(matches!(
        manager.call_tool("ok__fail", None).await,
        Err(CallError::UnknownTool(_))
    ));
    assert!(matches!(
        manager.call_tool("broken__echo", None).await,
        Err(CallError::NotReady(..))
    ));
    assert!(matches!(
        manager.call_tool("nothing", None).await,
        Err(CallError::UnknownTool(_))
    ));

    let pid = pid_in_log(&tmp.path().join("mcp-ok.log"));
    assert!(is_alive(pid));
    manager.shutdown().await;
    let mut gone = false;
    for _ in 0..50 {
        if !is_alive(pid) {
            gone = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(gone, "mock-mcp {pid} still running after shutdown");
}

#[tokio::test]
async fn a_crashed_server_restarts_once() {
    let tmp = tempfile::tempdir().unwrap();
    let entries = [stdio("crashy", &["--crash-after-calls", "1"])];
    let (manager, mut events) =
        McpManager::start(&entries, tmp.path().to_path_buf(), Default::default()).await;
    let echo = || json!({"text": "hi"}).as_object().cloned();

    assert_eq!(
        text(&manager.call_tool("crashy__echo", echo()).await.unwrap()),
        "hi"
    );
    // It crashes after answering; the manager restarts it once.
    wait_event(&mut events, |e| matches!(e, McpEvent::ServerStatus { .. })).await;
    for _ in 0..100 {
        if status(&manager, "crashy").await == ServerStatus::Ready {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let view = manager.servers().await.remove(0);
    assert_eq!((view.status, view.restarts), (ServerStatus::Ready, 1));
    assert_eq!(
        text(&manager.call_tool("crashy__echo", echo()).await.unwrap()),
        "hi"
    );

    // The second crash is final. A restart sends two status events (crashed, then ready), so
    // an event may already be waiting here: wait for the status itself, not for an event
    // (15.2: a fixed 300 ms sleep failed under load).
    let mut failed = false;
    for _ in 0..100 {
        if matches!(status(&manager, "crashy").await, ServerStatus::Failed(_)) {
            failed = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(failed, "the second crash should be final");
    assert!(manager.call_tool("crashy__echo", echo()).await.is_err());
    manager.shutdown().await;
}

#[tokio::test]
async fn changed_lists_are_followed_and_slow_calls_time_out() {
    let tmp = tempfile::tempdir().unwrap();
    let mut entry = stdio("dyn", &["--dynamic-tools"]);
    entry.timeout_secs = 5; // also the start limit: 1 s failed to start mock-mcp under load (15.3)
    let (manager, mut events) =
        McpManager::start(&[entry], tmp.path().to_path_buf(), Default::default()).await;
    assert!(!manager.tools().await.iter().any(|(n, _)| n == "dyn__extra"));
    manager.call_tool("dyn__grow", None).await.unwrap();
    wait_event(&mut events, |e| matches!(e, McpEvent::ListsChanged { .. })).await;
    assert!(manager.tools().await.iter().any(|(n, _)| n == "dyn__extra"));
    assert_eq!(
        text(&manager.call_tool("dyn__extra", None).await.unwrap()),
        "extra here"
    );

    let slow = json!({"seconds": 60}).as_object().cloned();
    let error = manager.call_tool("dyn__slow", slow).await.unwrap_err();
    assert!(matches!(error, CallError::Timeout(5)), "{error}");
    // The server was told to stop that request (waited for, not a fixed sleep: 15.2).
    let log_path = tmp.path().join("mcp-dyn.log");
    let mut log = String::new();
    for _ in 0..100 {
        log = std::fs::read_to_string(&log_path).unwrap_or_default();
        if log.contains("cancelled request") {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(log.contains("cancelled request"), "{log}");
    manager.shutdown().await;
}

#[tokio::test]
async fn http_servers_with_env_secrets_in_headers() {
    let tmp = tempfile::tempdir().unwrap();
    // A `slimllm mcp` HTTP server that requires a bearer key.
    let paths = AppPaths::from_roots(tmp.path().join("c"), tmp.path().join("d"), None);
    let server = SlimServer::new(ServerContext {
        config: Config::default(),
        config_path: None,
        paths,
        client: ClientSettings {
            base_url: "http://127.0.0.1:1".into(),
            api_key: None,
            model: None,
        },
        exe: "x".into(),
    })
    .unwrap();
    let app = slimllm_mcp::http::router(server, Some(Arc::new(vec!["sl-http-key".into()])));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await });

    // SAFETY: nextest runs each test in its own process, and nothing else here reads the
    // environment concurrently.
    unsafe { std::env::set_var("SLIMLLM_TEST_HTTP_KEY", "sl-http-key") };
    let entry = |name: &str, header: &str| McpServerEntry {
        name: name.into(),
        transport: McpTransport::Http,
        command: None,
        url: Some(url.clone()),
        headers: [("Authorization".to_owned(), header.to_owned())].into(),
        ..stdio(name, &[])
    };
    let entries = [
        entry("good", "Bearer ${SLIMLLM_TEST_HTTP_KEY}"),
        entry("wrong", "Bearer nope"),
        entry("unset", "Bearer ${SLIMLLM_TEST_UNSET_VAR_7}"),
    ];
    let (manager, _events) =
        McpManager::start(&entries, tmp.path().to_path_buf(), Default::default()).await;
    assert_eq!(status(&manager, "good").await, ServerStatus::Ready);
    assert!(matches!(
        status(&manager, "wrong").await,
        ServerStatus::Failed(_)
    ));
    let ServerStatus::Failed(why) = status(&manager, "unset").await else {
        panic!("unset should fail")
    };
    assert!(why.contains("SLIMLLM_TEST_UNSET_VAR_7"), "{why}");
    let names: Vec<String> = manager.tools().await.into_iter().map(|(n, _)| n).collect();
    assert!(names.is_empty(), "unnamed remote keys default to no grants");
    manager.shutdown().await;
}
