//! `slimllm mcp`: SlimLLM as an MCP server on stdio (task 6.4) or Streamable HTTP (6.5).

use anyhow::Context as _;
use slimllm_core::client::{ClientOverrides, resolve_client};
use slimllm_core::engine::api_keys;
use slimllm_mcp::http::{DEFAULT_HTTP_PORT, HttpOptions, serve_http};
use slimllm_mcp::{ServerContext, SlimServer};

use crate::Ctx;

#[derive(Debug, clap::Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct McpArgs {
    /// Without a subcommand: serve SlimLLM to MCP hosts.
    #[command(subcommand)]
    pub command: Option<crate::mcp_client::McpCommand>,
    /// Serve over Streamable HTTP at http://HOST:PORT/mcp instead of stdin/stdout.
    #[arg(long)]
    pub http: bool,
    /// HTTP address (default 127.0.0.1). Another address needs [engine] allow_remote and an
    /// API key; clients then send `Authorization: Bearer <key>`.
    #[arg(long, requires = "http")]
    pub host: Option<String>,
    /// HTTP port (default 8091).
    #[arg(long, requires = "http")]
    pub port: Option<u16>,
}

pub async fn serve(ctx: Ctx, args: McpArgs) -> anyhow::Result<()> {
    let log = ctx.paths.logs_dir().join("slimllm-mcp.log");
    crate::logging::to_file(&log).with_context(|| format!("cannot open '{}'", log.display()))?;
    let client = resolve_client(
        &ctx.config,
        &ctx.paths,
        ClientOverrides::from_env(None, None),
    )?;
    let exe = std::env::current_exe().context("cannot find the slimllm executable")?;
    let options = HttpOptions {
        host: args.host.unwrap_or_else(|| "127.0.0.1".into()),
        port: args.port.unwrap_or(DEFAULT_HTTP_PORT),
        allow_remote: ctx.config.engine.allow_remote,
        keys: api_keys(&ctx.paths),
        key_file: ctx.paths.api_key_file(),
        grants: ctx.config.mcp_server.grants.clone(),
    };
    #[cfg(feature = "voice")]
    let voice = slimllm_mcp::real_voice_options(ctx.paths.data_dir(), ctx.paths.install_dir());
    let server = SlimServer::new(ServerContext {
        config: ctx.config,
        config_path: ctx.config_path,
        paths: ctx.paths,
        client,
        exe,
    })?;
    #[cfg(feature = "voice")]
    let server = server.with_voice(voice);
    let images = server.clone();
    if args.http {
        tracing::info!(tools = ?server.tool_names(), "MCP server starting on HTTP");
        let served = serve_http(server, options, |address| {
            println!("SlimLLM MCP server: http://{address}/mcp (Ctrl-C stops it)");
            println!("Log: {}", log.display());
        })
        .await;
        images.release_images().await;
        served?;
        return Ok(());
    }
    tracing::info!(tools = ?server.tool_names(), "MCP server starting on stdio");
    let served = slimllm_mcp::serve_stdio(server).await;
    images.release_images().await;
    served?;
    tracing::info!("MCP server stopped (the host closed the connection)");
    Ok(())
}
