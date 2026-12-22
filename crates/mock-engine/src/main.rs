//! Fake llama-server binary for SlimLLM tests.

use clap::Parser;

#[tokio::main]
async fn main() -> std::io::Result<()> {
    mock_engine::run(mock_engine::Args::parse()).await
}
