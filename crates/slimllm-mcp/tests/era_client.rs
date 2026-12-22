//! The client against servers of both MCP revisions (2025-11-25 with the handshake and
//! 2026-07-28 without), over stdio and HTTP, and the `protocol` key that pins one.

use mock_engine::mcp::Era;
use serde_json::json;
use slimllm_core::mcp_config::{McpProtocol, McpServerEntry, McpTransport};
use slimllm_mcp::client::{McpManager, ServerStatus, ServerView};

const OLD: &str = "2025-11-25";
const NEW: &str = "2026-07-28";

fn entry(name: &str, protocol: McpProtocol) -> McpServerEntry {
    McpServerEntry {
        name: name.into(),
        transport: McpTransport::Stdio,
        command: None,
        args: Vec::new(),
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
        log_level: Some("info".into()),
        protocol,
    }
}

fn stdio(name: &str, era: &str, protocol: McpProtocol) -> McpServerEntry {
    McpServerEntry {
        command: Some(mock_engine::binaries::mock_mcp().display().to_string()),
        args: vec!["--era".into(), era.into()],
        ..entry(name, protocol)
    }
}

async fn http(name: &str, era: Era, protocol: McpProtocol) -> McpServerEntry {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/mcp", listener.local_addr().unwrap());
    let router = mock_engine::mcp_http::router(era);
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    McpServerEntry {
        transport: McpTransport::Http,
        url: Some(url),
        ..entry(name, protocol)
    }
}

async fn start(entries: &[McpServerEntry]) -> (McpManager, Vec<ServerView>, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let (manager, _events) =
        McpManager::start(entries, dir.path().to_path_buf(), Default::default()).await;
    let views = manager.servers().await;
    (manager, views, dir)
}

async fn ready_and_echoes(entries: Vec<McpServerEntry>, revisions: [&str; 3]) {
    let (manager, views, _dir) = start(&entries).await;
    assert_eq!(views.len(), 3);
    for (view, revision) in views.iter().zip(revisions) {
        assert_eq!(view.status, ServerStatus::Ready, "{}", view.name);
        assert_eq!(view.revision.as_deref(), Some(revision), "{}", view.name);
        let arguments = json!({"text": "hi"}).as_object().cloned();
        let result = manager
            .call_tool(&format!("{}__echo", view.name), arguments)
            .await
            .unwrap();
        let text: String = result
            .content
            .iter()
            .filter_map(|c| c.as_text().map(|t| t.text.clone()))
            .collect();
        assert_eq!(text, "hi", "{}", view.name);
    }
    manager.shutdown().await;
}

#[tokio::test]
async fn stdio_servers_of_both_revisions() {
    let auto = McpProtocol::Auto;
    let entries = vec![
        stdio("old", "legacy", auto),
        stdio("new", "modern", auto),
        stdio("both", "dual", auto),
    ];
    ready_and_echoes(entries, [OLD, NEW, NEW]).await;
}

#[tokio::test]
async fn http_servers_of_both_revisions() {
    let auto = McpProtocol::Auto;
    let entries = vec![
        http("old", Era::Legacy, auto).await,
        http("new", Era::Modern, auto).await,
        http("both", Era::Dual, auto).await,
    ];
    ready_and_echoes(entries, [OLD, NEW, NEW]).await;
}

#[tokio::test]
async fn protocol_pins_the_revision_of_a_dual_server() {
    let entries = vec![
        stdio("old", "dual", McpProtocol::Legacy),
        stdio("new", "dual", McpProtocol::Modern),
        http("web", Era::Dual, McpProtocol::Legacy).await,
    ];
    ready_and_echoes(entries, [OLD, NEW, OLD]).await;
}

#[tokio::test]
async fn a_pinned_protocol_the_server_lacks_fails() {
    let entries = vec![
        stdio("a", "modern", McpProtocol::Legacy),
        stdio("b", "legacy", McpProtocol::Modern),
        http("c", Era::Modern, McpProtocol::Legacy).await,
        http("d", Era::Legacy, McpProtocol::Modern).await,
    ];
    let (manager, views, _dir) = start(&entries).await;
    assert_eq!(views.len(), 4);
    for view in views {
        let ServerStatus::Failed(why) = &view.status else {
            panic!("{}: {:?}", view.name, view.status);
        };
        assert!(
            !why.is_empty() && !why.starts_with("did not start"),
            "{why}"
        );
        assert_eq!(view.revision, None, "{}", view.name);
    }
    manager.shutdown().await;
}
