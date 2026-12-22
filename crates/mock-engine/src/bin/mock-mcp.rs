//! Fake MCP server (stdio) for SlimLLM tests.

use clap::Parser;

#[tokio::main]
async fn main() -> std::io::Result<()> {
    mock_engine::mcp::run(mock_engine::mcp::McpArgs::parse()).await
}
