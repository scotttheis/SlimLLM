//! Shared core types and services for the SlimLLM workspace.

pub mod app_info;
pub mod audio_config;
pub mod chat;
pub mod chat_tools;
pub mod chats;
pub mod cli_window;
pub mod client;
pub mod compact;
pub mod config;
pub mod cuda_libs;
pub mod download;
pub mod embed_index;
pub mod embeddings;
pub mod engine;
pub mod errlog;
mod error;
pub mod favorites;
pub mod gpu_memory;
pub mod hf;
pub mod images_config;
pub mod keep_loaded;
pub mod keys;
pub mod mcp_config;
pub mod models;
pub mod panes;
pub mod paths;
pub mod presets;
pub mod secret;
pub mod setup;
pub mod spell;
mod spell_affix;
pub mod updates;
pub mod voice_config;
pub mod window;

pub use error::{Error, Result};
pub mod models_config;
