//! Opening the connection to one `[[mcp]]` server: a hidden child process (stdio) or a
//! Streamable HTTP client, with `${VAR}` references expanded.

use std::collections::HashMap;
use std::process::Stdio;

use rmcp::RoleClient;
use rmcp::service::{ClientLifecycleMode, ClientServiceExt as _, RunningService};
use rmcp::transport::streamable_http_client::StreamableHttpClientTransportConfig;
use rmcp::transport::{StreamableHttpClientTransport, TokioChildProcess};
use slimllm_core::mcp_config::{McpProtocol, McpServerEntry, McpTransport, expand_env};

use crate::client::handler::Handler;
use crate::{MODERN_VERSION, PROTOCOL_VERSION};

/// How the client starts a session, from the entry's `protocol` key.
fn lifecycle(protocol: McpProtocol) -> ClientLifecycleMode {
    match protocol {
        McpProtocol::Auto => ClientLifecycleMode::Auto {
            preferred_versions: vec![MODERN_VERSION],
            legacy_version: Some(PROTOCOL_VERSION),
        },
        McpProtocol::Legacy => ClientLifecycleMode::Initialize,
        McpProtocol::Modern => ClientLifecycleMode::Discover {
            preferred_versions: vec![MODERN_VERSION],
        },
    }
}

pub(crate) async fn start_service(
    entry: &McpServerEntry,
    handler: Handler,
    log_path: &std::path::Path,
) -> Result<RunningService<RoleClient, Handler>, String> {
    match entry.transport {
        McpTransport::Stdio => {
            let command = entry.command.as_deref().unwrap_or_default();
            let mut cmd =
                tokio::process::Command::new(expand_env(command).map_err(|e| e.to_string())?);
            for arg in &entry.args {
                cmd.arg(expand_env(arg).map_err(|e| e.to_string())?);
            }
            for (key, value) in &entry.env {
                cmd.env(key, expand_env(value).map_err(|e| e.to_string())?);
            }
            if let Some(cwd) = &entry.cwd {
                cmd.current_dir(cwd);
            }
            slimllm_core::engine::process::hide(&mut cmd);
            if let Some(dir) = log_path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let stderr = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(log_path)
                .map_err(|e| format!("cannot open '{}': {e}", log_path.display()))?;
            let (transport, _) = TokioChildProcess::builder(cmd)
                .stderr(Stdio::from(stderr))
                .spawn()
                .map_err(|e| format!("cannot start '{command}': {e}"))?;
            handler
                .serve_with_lifecycle(transport, lifecycle(entry.protocol))
                .await
                .map_err(|e| e.to_string())
        }
        McpTransport::Http => {
            let url = entry.url.as_deref().unwrap_or_default();
            let mut headers = HashMap::new();
            for (name, value) in &entry.headers {
                let value = expand_env(value).map_err(|e| e.to_string())?;
                let name = axum::http::HeaderName::try_from(name.as_str())
                    .map_err(|e| format!("header '{name}': {e}"))?;
                let value = axum::http::HeaderValue::try_from(value)
                    .map_err(|e| format!("header value: {e}"))?;
                headers.insert(name, value);
            }
            let config = StreamableHttpClientTransportConfig::with_uri(url).custom_headers(headers);
            let transport = StreamableHttpClientTransport::from_config(config);
            handler
                .serve_with_lifecycle(transport, lifecycle(entry.protocol))
                .await
                .map_err(|e| e.to_string())
        }
    }
}

/// `logging/setLevel` from the config. A server without logging answers with an error,
/// which is only logged.
#[allow(deprecated)] // MCP logging: deprecated from 2026-07-28, part of 2025-11-25
pub(crate) async fn set_log_level(peer: &rmcp::Peer<RoleClient>, server: &str, level: &str) {
    use rmcp::model::{LoggingLevel, SetLevelRequestParams};
    let level = match level {
        "debug" => LoggingLevel::Debug,
        "info" => LoggingLevel::Info,
        "notice" => LoggingLevel::Notice,
        "warning" => LoggingLevel::Warning,
        "error" => LoggingLevel::Error,
        "critical" => LoggingLevel::Critical,
        "alert" => LoggingLevel::Alert,
        _ => LoggingLevel::Emergency,
    };
    if let Err(error) = peer.set_level(SetLevelRequestParams::new(level)).await {
        tracing::info!(%server, %error, "logging/setLevel not accepted");
    }
}
