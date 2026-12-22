//! MCP tools for saved chats, chat presets, prompts, models and load profiles.

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::schemars::{self, JsonSchema};
use rmcp::{tool, tool_router};
use serde::Deserialize;
use serde_json::{Value, json};
use slimllm_core::chats::{Chat, ChatStore, JsonChatStore};
use slimllm_core::presets::{Preset, PresetFile, SystemPrompt};

use crate::server::SlimServer;

fn success(value: impl Into<String>) -> CallToolResult {
    CallToolResult::success(vec![ContentBlock::text(value)])
}

fn data(value: impl serde::Serialize) -> CallToolResult {
    match serde_json::to_value(value) {
        Ok(value) => CallToolResult::structured(value),
        Err(error) => CallToolResult::error(vec![ContentBlock::text(error.to_string())]),
    }
}

fn failure(error: impl std::fmt::Display) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(error.to_string())])
}

/// `save_saved_chat` promises that an omitted id creates a new chat, so a caller writing a
/// new chat by hand may leave out what SlimLLM would make up anyway: the id (filled in later),
/// the optional fields, and the times (now). Fields that are present are kept as given.
fn with_new_chat_defaults(chat: Value) -> Value {
    let Value::Object(given) = chat else {
        return chat;
    };
    let fresh = Chat::new();
    let now = fresh.created.clone();
    let Ok(Value::Object(mut full)) = serde_json::to_value(fresh) else {
        return Value::Object(given);
    };
    full.insert("id".into(), Value::String(String::new()));
    full.extend(given);
    if let Some(Value::Array(messages)) = full.get_mut("messages") {
        for message in messages.iter_mut().filter_map(Value::as_object_mut) {
            message
                .entry("time")
                .or_insert_with(|| Value::String(now.clone()));
        }
    }
    Value::Object(full)
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct IdParams {
    /// Saved chat id.
    pub id: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DeleteChatParams {
    /// Saved chat id. Leave out when `all` is true.
    #[serde(default)]
    pub id: Option<String>,
    /// Delete every saved chat (Clear history).
    #[serde(default)]
    pub all: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct CreateChatParams {
    /// Optional title. An empty or omitted title uses "New chat".
    pub title: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SaveChatParams {
    /// The complete versioned chat JSON returned by `get_saved_chat`; omit `id` to create a new chat.
    pub chat: Value,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct RenameChatParams {
    /// Saved chat id.
    pub id: String,
    /// New title; must not be blank.
    pub title: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PresetParams {
    /// Complete sampler preset object, for example {"name":"precise","temperature":0.2}.
    pub preset: Value,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct NameParams {
    /// Name of the saved sampler preset or system prompt.
    pub name: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PromptParams {
    /// Name of the system prompt (replaces one with that name).
    pub name: String,
    #[serde(default)]
    /// Short note shown in lists; optional.
    pub description: String,
    /// The system prompt text.
    pub prompt: String,
}

#[tool_router(router = catalog_router, vis = "pub")]
impl SlimServer {
    #[tool(
        description = "List saved chats, newest first. Returns titles, ids, model names, timestamps and message counts; it never includes the API key file.",
        annotations(
            title = "List saved chats",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn list_saved_chats(&self) -> CallToolResult {
        match JsonChatStore::new(self.ctx.paths.chats_dir()).list() {
            Ok(list) => data(
                list.chats
                    .into_iter()
                    .map(|chat| {
                        json!({
                            "id": chat.id, "title": chat.title, "model": chat.model,
                            "updated": chat.updated, "message_count": chat.message_count
                        })
                    })
                    .collect::<Vec<_>>(),
            ),
            Err(error) => failure(error),
        }
    }

    #[tool(
        description = "Read one saved chat by id, including its messages and tool-call history.",
        annotations(
            title = "Read saved chat",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn get_saved_chat(&self, Parameters(params): Parameters<IdParams>) -> CallToolResult {
        match JsonChatStore::new(self.ctx.paths.chats_dir()).load(&params.id) {
            Ok(chat) => data(chat),
            Err(error) => failure(error),
        }
    }

    #[tool(
        description = "Create a new empty saved chat. Ask the user to approve writing one chat file first.",
        annotations(
            title = "Create saved chat",
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn create_saved_chat(
        &self,
        Parameters(params): Parameters<CreateChatParams>,
    ) -> CallToolResult {
        let mut chat = Chat::new();
        if let Some(title) = params
            .title
            .map(|title| title.trim().to_owned())
            .filter(|title| !title.is_empty())
        {
            chat.title = title;
        }
        let id = chat.id.clone();
        match JsonChatStore::new(self.ctx.paths.chats_dir()).save(&mut chat) {
            Ok(()) => data(json!({"id": id, "title": chat.title, "saved": true})),
            Err(error) => failure(error),
        }
    }

    #[tool(
        description = "Save a full chat object previously read with `get_saved_chat`. An omitted id creates a new chat; an existing id replaces only that chat file. The caller must get user approval before writing.",
        annotations(
            title = "Save saved chat",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn save_saved_chat(
        &self,
        Parameters(params): Parameters<SaveChatParams>,
    ) -> CallToolResult {
        let mut chat = match serde_json::from_value::<Chat>(with_new_chat_defaults(params.chat)) {
            Ok(chat) => chat,
            Err(error) => return failure(format!("invalid chat object: {error}")),
        };
        if chat.id.trim().is_empty() {
            chat.id = Chat::new().id;
        }
        let id = chat.id.clone();
        match JsonChatStore::new(self.ctx.paths.chats_dir()).save(&mut chat) {
            Ok(()) => data(json!({"id": id, "title": chat.title, "saved": true})),
            Err(error) => failure(error),
        }
    }

    #[tool(
        description = "Rename one saved chat. Ask the user to approve changing its saved chat file first.",
        annotations(
            title = "Rename saved chat",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn rename_saved_chat(
        &self,
        Parameters(params): Parameters<RenameChatParams>,
    ) -> CallToolResult {
        let title = params.title.trim();
        if title.is_empty() {
            return failure("chat title must not be blank");
        }
        let store = JsonChatStore::new(self.ctx.paths.chats_dir());
        let mut chat = match store.load(&params.id) {
            Ok(chat) => chat,
            Err(error) => return failure(error),
        };
        chat.title = title.to_owned();
        match store.save(&mut chat) {
            Ok(()) => success(format!("Renamed chat '{}' to '{}'.", params.id, title)),
            Err(error) => failure(error),
        }
    }

    #[tool(
        description = "Delete one saved chat by id, or every saved chat with all=true (Clear history). This cannot be undone; ask the user to approve first.",
        annotations(
            title = "Delete saved chat",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn delete_saved_chat(
        &self,
        Parameters(params): Parameters<DeleteChatParams>,
    ) -> CallToolResult {
        let store = JsonChatStore::new(self.ctx.paths.chats_dir());
        match (params.id, params.all) {
            (Some(id), false) => match store.delete(&id) {
                Ok(()) => success(format!("Deleted saved chat '{id}'.")),
                Err(error) => failure(error),
            },
            (None, true) => {
                let deleted = store.list().and_then(|list| {
                    list.chats.iter().try_for_each(|c| store.delete(&c.id))?;
                    Ok(list.chats.len())
                });
                match deleted {
                    Ok(count) => success(format!("Deleted {count} saved chats.")),
                    Err(error) => failure(error),
                }
            }
            _ => failure("give either a chat id or all=true"),
        }
    }

    #[tool(
        description = "List sampler presets and system prompts, including the built-in defaults when no file has been saved.",
        annotations(
            title = "List chat presets",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn list_chat_presets(&self) -> CallToolResult {
        match PresetFile::load(&self.ctx.paths.chat_presets_file()) {
            Ok(file) => data(file),
            Err(error) => failure(error),
        }
    }

    #[tool(
        description = "Create or replace one sampler preset in chat_presets.json. The caller must get user approval before writing.",
        annotations(
            title = "Save sampler preset",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn save_sampler_preset(
        &self,
        Parameters(params): Parameters<PresetParams>,
    ) -> CallToolResult {
        let preset = match serde_json::from_value::<Preset>(params.preset) {
            Ok(preset) if !preset.name.trim().is_empty() => preset,
            Ok(_) => return failure("preset name must not be blank"),
            Err(error) => return failure(format!("invalid sampler preset: {error}")),
        };
        let path = self.ctx.paths.chat_presets_file();
        let mut file = match PresetFile::load(&path) {
            Ok(file) => file,
            Err(error) => return failure(error),
        };
        if let Some(existing) = file
            .presets
            .iter_mut()
            .find(|item| item.name == preset.name)
        {
            *existing = preset.clone();
        } else {
            file.presets.push(preset.clone());
        }
        match file.save(&path) {
            Ok(()) => success(format!("Saved sampler preset '{}'.", preset.name)),
            Err(error) => failure(error),
        }
    }

    #[tool(
        description = "Delete a sampler preset by name. Ask the user to approve changing chat_presets.json first.",
        annotations(
            title = "Delete sampler preset",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn delete_sampler_preset(
        &self,
        Parameters(params): Parameters<NameParams>,
    ) -> CallToolResult {
        let path = self.ctx.paths.chat_presets_file();
        let mut file = match PresetFile::load(&path) {
            Ok(file) => file,
            Err(error) => return failure(error),
        };
        let old = file.presets.len();
        file.presets.retain(|item| item.name != params.name);
        if file.presets.len() == old {
            return failure(format!("no sampler preset named '{}'", params.name));
        }
        match file.save(&path) {
            Ok(()) => success(format!("Deleted sampler preset '{}'.", params.name)),
            Err(error) => failure(error),
        }
    }

    #[tool(
        description = "Create or replace one named system prompt in chat_presets.json. The caller must get user approval before writing.",
        annotations(
            title = "Save system prompt",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn save_system_prompt(
        &self,
        Parameters(params): Parameters<PromptParams>,
    ) -> CallToolResult {
        if params.name.trim().is_empty() || params.prompt.trim().is_empty() {
            return failure("system prompt name and prompt text must not be blank");
        }
        let path = self.ctx.paths.chat_presets_file();
        let mut file = match PresetFile::load(&path) {
            Ok(file) => file,
            Err(error) => return failure(error),
        };
        let prompt = SystemPrompt {
            name: params.name.clone(),
            description: params.description,
            prompt: params.prompt,
        };
        if let Some(existing) = file
            .system_prompts
            .iter_mut()
            .find(|item| item.name == prompt.name)
        {
            *existing = prompt;
        } else {
            file.system_prompts.push(prompt);
        }
        match file.save(&path) {
            Ok(()) => success(format!("Saved system prompt '{}'.", params.name)),
            Err(error) => failure(error),
        }
    }

    #[tool(
        description = "Delete a named system prompt. Ask the user to approve changing chat_presets.json first.",
        annotations(
            title = "Delete system prompt",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn delete_system_prompt(
        &self,
        Parameters(params): Parameters<NameParams>,
    ) -> CallToolResult {
        let path = self.ctx.paths.chat_presets_file();
        let mut file = match PresetFile::load(&path) {
            Ok(file) => file,
            Err(error) => return failure(error),
        };
        let old = file.system_prompts.len();
        file.system_prompts.retain(|item| item.name != params.name);
        if file.system_prompts.len() == old {
            return failure(format!("no system prompt named '{}'", params.name));
        }
        match file.save(&path) {
            Ok(()) => success(format!("Deleted system prompt '{}'.", params.name)),
            Err(error) => failure(error),
        }
    }
}
