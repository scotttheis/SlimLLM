//! Resources and prompts of `slimllm mcp` (task 6.5).
//!
//! Resources: `slimllm://config` (effective config; key values never shown),
//! `slimllm://logs/engine` (last 200 lines), `slimllm://models`, and saved chats
//! `slimllm://chats/{id}`. Prompts: each system prompt (`system_<name>`) and sampler preset
//! (`preset_<name>`) from `chat_presets.json`; none while that file does not exist.

use rmcp::ErrorData;
use rmcp::model::{
    GetPromptResult, Prompt, PromptMessage, ReadResourceResult, Resource, ResourceContents,
    ResourceTemplate, Role,
};
use serde_json::{Value, json};
use slimllm_core::chats::{ChatStore, JsonChatStore};
use slimllm_core::engine::control;
use slimllm_core::presets::PresetFile;

use crate::server::ServerContext;

const CONFIG: &str = "slimllm://config";
const ENGINE_LOG: &str = "slimllm://logs/engine";
const MODELS: &str = "slimllm://models";
const CHATS: &str = "slimllm://chats/";
const LOG_LINES: usize = 200;

pub fn list(ctx: &ServerContext) -> Vec<Resource> {
    let mut resources = vec![
        Resource::new(CONFIG, "config")
            .with_description("SlimLLM's effective configuration (API key values hidden)")
            .with_mime_type("application/json"),
        Resource::new(ENGINE_LOG, "engine log")
            .with_description("Last 200 lines of the llama-server log")
            .with_mime_type("text/plain"),
        Resource::new(MODELS, "models")
            .with_description("Models from the running engine, else the GGUF files")
            .with_mime_type("application/json"),
    ];
    let store = JsonChatStore::new(ctx.paths.chats_dir());
    if let Ok(list) = store.list() {
        for chat in list.chats {
            resources.push(
                Resource::new(
                    format!("{CHATS}{}", chat.id),
                    format!("chat: {}", chat.title),
                )
                .with_description(format!(
                    "Saved chat, {} messages, updated {}",
                    chat.message_count, chat.updated
                ))
                .with_mime_type("application/json"),
            );
        }
    }
    resources
}

pub fn templates() -> Vec<ResourceTemplate> {
    vec![
        ResourceTemplate::new(format!("{CHATS}{{id}}"), "saved chat")
            .with_description("A saved SlimLLM chat (the JSON file) by id")
            .with_mime_type("application/json"),
    ]
}

pub async fn read(ctx: &ServerContext, uri: &str) -> Result<ReadResourceResult, ErrorData> {
    let text = match uri {
        CONFIG => config_json(ctx).to_string(),
        ENGINE_LOG => {
            let path = ctx.paths.logs_dir().join("llama-server.log");
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            let lines: Vec<&str> = text.lines().collect();
            lines[lines.len().saturating_sub(LOG_LINES)..].join("\n")
        }
        MODELS => {
            let list = control::list_models(&ctx.paths)
                .await
                .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
            serde_json::to_string_pretty(&list).unwrap_or_default()
        }
        _ => match uri.strip_prefix(CHATS) {
            Some(id) => {
                let chat = JsonChatStore::new(ctx.paths.chats_dir())
                    .load(id)
                    .map_err(|_| not_found(uri))?;
                serde_json::to_string_pretty(&chat).unwrap_or_default()
            }
            None => return Err(not_found(uri)),
        },
    };
    let mime = if uri == ENGINE_LOG {
        "text/plain"
    } else {
        "application/json"
    };
    Ok(ReadResourceResult::new(vec![
        ResourceContents::text(text, uri).with_mime_type(mime),
    ]))
}

fn not_found(uri: &str) -> ErrorData {
    ErrorData::resource_not_found(format!("no resource {uri}"), Some(json!({"uri": uri})))
}

/// The config as JSON with the client key replaced and the key file's path (never its
/// contents) added.
fn config_json(ctx: &ServerContext) -> Value {
    let mut config = serde_json::to_value(&ctx.config).unwrap_or_default();
    if !config["client"]["key"].is_null() {
        config["client"]["key"] = json!("(set; hidden)");
    }
    // `[[mcp]]` env and header values may be secrets unless they are `${VAR}` references.
    if let Some(entries) = config["mcp"].as_array_mut() {
        for entry in entries {
            for field in ["env", "headers"] {
                if let Some(map) = entry[field].as_object_mut() {
                    for value in map.values_mut() {
                        if !value.as_str().is_some_and(|v| v.contains("${")) {
                            *value = json!("(hidden)");
                        }
                    }
                }
            }
        }
    }
    config["api_key_file"] = json!(ctx.paths.api_key_file());
    config["data_dir"] = json!(ctx.paths.data_dir());
    config["models_dir"] = json!(ctx.paths.models_dir());
    config
}

/// Prompts exist only when the user saved a presets file.
fn presets(ctx: &ServerContext) -> Option<PresetFile> {
    let path = ctx.paths.chat_presets_file();
    path.exists()
        .then(|| PresetFile::load(&path).ok())
        .flatten()
}

pub fn prompts(ctx: &ServerContext) -> Vec<Prompt> {
    let Some(file) = presets(ctx) else {
        return Vec::new();
    };
    let system = file.system_prompts.iter().map(|p| {
        let about = if p.description.is_empty() {
            format!("SlimLLM system prompt '{}'", p.name)
        } else {
            p.description.clone()
        };
        Prompt::new(format!("system_{}", p.name), Some(about), None)
    });
    let presets = file.presets.iter().map(|p| {
        let about = format!("SlimLLM sampler preset '{}'", p.name);
        Prompt::new(format!("preset_{}", p.name), Some(about), None)
    });
    system.chain(presets).collect()
}

pub fn get_prompt(ctx: &ServerContext, name: &str) -> Result<GetPromptResult, ErrorData> {
    let unknown = || ErrorData::invalid_params(format!("unknown prompt '{name}'"), None);
    let file = presets(ctx).ok_or_else(unknown)?;
    if let Some(prompt) = name
        .strip_prefix("system_")
        .and_then(|n| file.system_prompt(n))
    {
        return Ok(
            GetPromptResult::new(vec![PromptMessage::new_text(Role::User, &prompt.prompt)])
                .with_description(prompt.description.clone()),
        );
    }
    if let Some(preset) = name.strip_prefix("preset_").and_then(|n| file.preset(n)) {
        let settings = Value::Object(preset.params()).to_string();
        let text = format!("Use these sampler settings for the answer: {settings}");
        return Ok(
            GetPromptResult::new(vec![PromptMessage::new_text(Role::User, text)])
                .with_description(format!("Sampler preset '{}'", preset.name)),
        );
    }
    Err(unknown())
}
