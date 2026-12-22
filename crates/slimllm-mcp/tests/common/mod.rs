use rmcp::model::CallToolRequestParams;
use rmcp::service::RunningService;
use rmcp::{ClientHandler, RoleClient, ServiceExt as _};
use serde_json::Value;
use slimllm_core::client::ClientSettings;
use slimllm_core::config::Config;
use slimllm_core::mcp_config::{McpServerEntry, McpTransport};
use slimllm_core::paths::AppPaths;
use slimllm_mcp::{ServerContext, SlimServer};

#[derive(Clone, Default)]
pub struct Client;
impl ClientHandler for Client {}

pub struct Setup {
    pub _tmp: tempfile::TempDir,
    pub client: RunningService<RoleClient, Client>,
}

pub async fn setup(config: Config) -> Setup {
    let (tmp, client_io) = raw_server(config).await;
    Setup {
        _tmp: tmp,
        client: Client.serve(client_io).await.unwrap(),
    }
}

/// A running server on a temporary folder, and the client end of its pipe.
pub async fn raw_server(mut config: Config) -> (tempfile::TempDir, tokio::io::DuplexStream) {
    let engine_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let engine_url = format!("http://{}", engine_listener.local_addr().unwrap());
    tokio::spawn(mock_engine::serve_ready(engine_listener, true));
    let tmp = tempfile::tempdir().unwrap();
    let models = tmp.path().join("models");
    std::fs::create_dir_all(&models).unwrap();
    std::fs::write(models.join("tiny.Q4.gguf"), [0u8; 8]).unwrap();
    let data_dir = tmp.path().join("data");
    config.paths.data_dir = Some(data_dir.clone());
    config.engine.models_dir = Some(models.clone());
    let config_path = tmp.path().join("slimllm.toml");
    let escape = |path: &std::path::Path| {
        path.display()
            .to_string()
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
    };
    std::fs::write(
        &config_path,
        format!(
            "config_version = 1\n[paths]\ndata_dir = \"{}\"\n[engine]\nmodels_dir = \"{}\"\n",
            escape(&tmp.path().join("data")),
            escape(&models)
        ),
    )
    .unwrap();
    let paths = AppPaths::from_roots(tmp.path().join("config"), data_dir, Some(models));
    let server = SlimServer::new(ServerContext {
        config,
        config_path: Some(config_path),
        paths,
        client: ClientSettings {
            base_url: engine_url,
            api_key: None,
            model: None,
        },
        exe: "slimllm-not-used-here".into(),
    })
    .unwrap();
    let (server_io, client_io) = tokio::io::duplex(128 * 1024);
    tokio::spawn(async move {
        let running = server.serve(server_io).await.unwrap();
        let _ = running.waiting().await;
    });
    (tmp, client_io)
}

pub async fn call(setup: &Setup, name: &str, args: Value) -> rmcp::model::CallToolResult {
    let mut request = CallToolRequestParams::new(name.to_owned());
    if let Value::Object(args) = args {
        request = request.with_arguments(args);
    }
    setup.client.call_tool(request).await.unwrap()
}

#[allow(dead_code)]
pub fn mock_entry() -> McpServerEntry {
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
        auto_approve: vec!["echo".into()],
        timeout_secs: 10,
        sampling: false,
        elicitation: true,
        roots: Vec::new(),
        log_level: None,
        protocol: Default::default(),
    }
}
