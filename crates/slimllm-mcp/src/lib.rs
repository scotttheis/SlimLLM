//! MCP for SlimLLM (Phase 6): the `slimllm mcp` server, the MCP client manager and the
//! tool-call loop. Built on `rmcp` (the official Rust SDK). SlimLLM is dual-era: MCP
//! revision 2026-07-28 (no handshake) and 2025-11-25 with the `initialize` handshake (see
//! `docs/ENVIRONMENT.md`).

use rmcp::model::ProtocolVersion;

/// The handshake (legacy) MCP revision: the newest one with an `initialize` handshake,
/// which current hosts and third-party servers speak. SlimLLM is dual-era.
pub const PROTOCOL_VERSION: ProtocolVersion = ProtocolVersion::V_2025_11_25;
/// The modern MCP revision: no handshake, every request carries its own `_meta`.
pub const MODERN_VERSION: ProtocolVersion = ProtocolVersion::V_2026_07_28;

pub mod apps;
mod auth;
pub mod client;
pub mod computer;
pub mod context_fit;
mod game_chat;
pub mod http;
pub mod models_hub;
pub mod picture;
mod resources;
pub mod server;
#[cfg(feature = "audio")]
mod server_audio;
mod server_avatar;
mod server_avatar_now;
mod server_avatar_params;
pub mod server_avatar_tools;
mod server_background;
#[cfg(feature = "audio")]
pub use server_audio::AudioRuntimeOptions;
mod server_catalog;
mod server_chat_tools;
mod server_client_tools;
mod server_embeddings;
mod server_favorites;
mod server_handler;
mod server_images;
mod server_keep_loaded;
mod server_models;
mod server_names;
mod server_operations;
mod server_panes;
mod server_params;
mod server_personality;
mod server_profiles;
mod server_saved_chat;
mod server_setup;
mod server_spelling;
mod server_updates;
#[cfg(feature = "voice")]
mod server_voice;
#[cfg(feature = "voice")]
mod server_voice_work;
mod server_window;
#[cfg(feature = "voice")]
pub use server_voice::{EncoderFactory, VoiceToolOptions, real_voice_options};
pub mod toolloop;
pub mod web;
mod web_text;

pub use server::{ServerContext, SlimServer};

/// Serves `server` on stdin/stdout until the host closes the connection. Nothing else may
/// write to stdout, which carries the protocol.
pub async fn serve_stdio(server: SlimServer) -> slimllm_core::Result<()> {
    use rmcp::ServiceExt as _;
    let running = server
        .serve(rmcp::transport::stdio())
        .await
        .map_err(|error| slimllm_core::Error::Message(format!("MCP start failed: {error}")))?;
    running
        .waiting()
        .await
        .map_err(|error| slimllm_core::Error::Message(format!("MCP server failed: {error}")))?;
    Ok(())
}
