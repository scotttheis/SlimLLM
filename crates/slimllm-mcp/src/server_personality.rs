//! The Assistant tab's personalities over MCP (Rule 17): write, rename and delete them.
//! Which one an avatar has is chosen with `avatar_set`.

use std::collections::BTreeSet;
use std::path::Path;

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::CallToolResult;
use rmcp::schemars::{self, JsonSchema};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, tool, tool_router};
use serde::Deserialize;
use serde_json::json;
use slimllm_core::gestures::IDS;
use slimllm_core::panes::{self, ViewChange};
use slimllm_core::personalities::{DEFAULT, MAX_WORDS_CHARS, Personalities};

use crate::http::over_http;
use crate::server::SlimServer;
use crate::server_window::{failed, said};

const NOT_HTTP: &str = "Personalities are files on this computer, so this is not for HTTP.";

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct SavePersonalityParams {
    /// Which one: an existing name is changed, a new name is added.
    pub name: String,
    /// The personality in words: how it talks and behaves. Kept when left out.
    pub words: Option<String>,
    /// A new name for it.
    pub rename_to: Option<String>,
    /// The gestures that replies do not set off, replacing its list. Empty switches all on.
    pub gestures_off: Option<Vec<String>>,
    /// The voice it speaks with, a name from voice_list. Empty text: the avatar's own.
    pub voice: Option<String>,
}

#[derive(Debug, Default, Deserialize, JsonSchema)]
pub struct DeletePersonalityParams {
    /// The personality to delete, as avatar_get lists it.
    pub name: String,
}

/// What `avatar_set` does to the file.
pub(crate) struct Changes {
    pub book: Personalities,
    /// The switched-off gestures went to a personality, not to Default.
    pub took_gestures: bool,
}

/// `avatar_set`'s `personality` and `gestures_off` for this avatar; `None` when the file
/// stays as it is. Nothing is saved here.
pub(crate) fn changes(
    dir: &Path,
    avatar: Option<&str>,
    choose: Option<&str>,
    gestures_off: Option<&[String]>,
    avatars_own: &[String],
    voice: Option<&str>,
) -> Result<Option<Changes>, String> {
    let mut book = Personalities::load(dir).map_err(|error| error.to_string())?;
    if let Some(name) = choose
        && !book.choose(avatar, name.trim())
    {
        return Err(format!(
            "Nothing was changed: no personality named '{name}'; known: {}",
            known(&book)
        ));
    }
    let mut took_gestures = false;
    if let Some(off) = gestures_off
        && let Some(name) = book.of(avatar).map(|p| p.name.clone())
        && let Some(found) = book.get_mut(&name)
    {
        // The same as the avatar's own is no override.
        let off: BTreeSet<String> = off.iter().cloned().collect();
        let own: BTreeSet<String> = avatars_own.iter().cloned().collect();
        found.gestures_off = (off != own).then_some(off);
        took_gestures = true;
    }
    if let Some(voice) = voice {
        book.set_voice(avatar, some_voice(voice));
    }
    let changed = choose.is_some() || took_gestures || voice.is_some();
    Ok(changed.then_some(Changes {
        book,
        took_gestures,
    }))
}

fn some_voice(voice: &str) -> Option<String> {
    let voice = voice.trim();
    (!voice.is_empty()).then(|| voice.to_owned())
}

fn known(book: &Personalities) -> String {
    let names = book.list.iter().map(|p| p.name.as_str());
    std::iter::once(DEFAULT)
        .chain(names)
        .collect::<Vec<_>>()
        .join(", ")
}

#[tool_router(router = personality_router, vis = "pub(crate)")]
impl SlimServer {
    #[tool(
        description = "Write a personality for the Assistant tab's avatar: a name, the personality in words (told to the model in that tab), the gestures switched off and the voice (left out: the avatar's own). An existing name is changed, keeping what is left out; rename_to renames it. avatar_get lists them; avatar_set chooses one for the avatar. `Default` is built in and cannot be written.",
        annotations(
            title = "Save a personality",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn save_personality(
        &self,
        Parameters(params): Parameters<SavePersonalityParams>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        if over_http(&context.extensions) {
            return failed(NOT_HTTP);
        }
        let off = params.gestures_off.as_deref().unwrap_or_default();
        if let Some(name) = off.iter().find(|name| !IDS.contains(&name.as_str())) {
            return failed(format!(
                "Nothing was changed: no gesture named '{name}'; known: {}",
                IDS.join(", ")
            ));
        }
        let words = params.words.as_deref().map(str::len).unwrap_or_default();
        if words > MAX_WORDS_CHARS {
            return failed("Nothing was changed: the words are too long.");
        }
        if let Some(voice) = &params.voice
            && let Err(why) = self.avatar_voice_known(voice)
        {
            return failed(why);
        }
        let dir = self.ctx.paths.data_dir();
        let mut book = match Personalities::load(dir) {
            Ok(book) => book,
            Err(error) => return failed(error.to_string()),
        };
        let mut name = params.name.trim().to_owned();
        if book.get(&name).is_none() {
            // Add under a free name, then give it the asked-for one.
            let free = book.add();
            name = match book.rename(&free, &name) {
                Ok(name) => name,
                Err(why) => return failed(format!("Nothing was changed: {why}")),
            };
        }
        if let Some(new) = &params.rename_to {
            name = match book.rename(&name, new) {
                Ok(name) => name,
                Err(why) => return failed(format!("Nothing was changed: {why}")),
            };
        }
        let Some(found) = book.get_mut(&name) else {
            return failed("Nothing was changed: no such personality.");
        };
        if let Some(words) = params.words {
            found.words = words;
        }
        if let Some(off) = params.gestures_off {
            found.gestures_off = Some(off.into_iter().collect::<BTreeSet<_>>());
        }
        if let Some(voice) = &params.voice {
            found.voice = some_voice(voice);
        }
        match keep(dir, &book) {
            Ok(()) => said(
                format!("Saved the personality {name}."),
                json!({ "name": name, "personalities": book.list }),
            ),
            Err(error) => failed(error),
        }
    }

    #[tool(
        description = "Delete a personality of the Assistant tab's avatar. Avatars that had it go back to Default.",
        annotations(
            title = "Delete a personality",
            read_only_hint = false,
            destructive_hint = true,
            idempotent_hint = false,
            open_world_hint = false
        )
    )]
    async fn delete_personality(
        &self,
        Parameters(params): Parameters<DeletePersonalityParams>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        if over_http(&context.extensions) {
            return failed(NOT_HTTP);
        }
        let dir = self.ctx.paths.data_dir();
        let mut book = match Personalities::load(dir) {
            Ok(book) => book,
            Err(error) => return failed(error.to_string()),
        };
        let name = params.name.trim();
        if !book.remove(name) {
            return failed(format!(
                "Nothing was changed: no personality named '{name}'; known: {}",
                known(&book)
            ));
        }
        match keep(dir, &book) {
            Ok(()) => said(
                format!("Deleted the personality {name}."),
                json!({ "personalities": book.list }),
            ),
            Err(error) => failed(error),
        }
    }
}

impl SlimServer {
    /// Refuses a voice Voice does not have. Empty text takes the voice away.
    pub(crate) fn avatar_voice_known(&self, voice: &str) -> Result<(), String> {
        let voice = voice.trim();
        #[cfg(feature = "voice")]
        if !voice.is_empty()
            && let Some(names) = self.voice_names()
            && !names.iter().any(|name| name == voice)
        {
            return Err(format!(
                "Nothing was changed: no voice named '{voice}'; known: {}",
                names.join(", ")
            ));
        }
        let _ = voice;
        Ok(())
    }
}

/// Saves the file and has an open window read it again.
fn keep(dir: &Path, book: &Personalities) -> Result<(), String> {
    book.save(dir).map_err(|error| error.to_string())?;
    let change = ViewChange {
        personalities_changed: Some(true),
        ..ViewChange::default()
    };
    panes::change_view(dir, &change)
        .map(drop)
        .map_err(|error| format!("Saved, but the open window was not told: {error}"))
}
