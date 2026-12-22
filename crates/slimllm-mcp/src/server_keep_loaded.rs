//! "Keep loaded" over MCP (Rule 17): the minutes box under Load and Unload on each tab of the
//! desktop app (`slimllm_core::keep_loaded`).

use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::schemars::{self, JsonSchema};
use rmcp::{tool, tool_router};
use serde::Deserialize;
use serde_json::json;
use slimllm_core::engine::RouterClient;
use slimllm_core::keep_loaded::{KeepLoaded, MAX_MINUTES};
use tokio::time::Instant;

use crate::server::SlimServer;

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum KeepTab {
    Chat,
    Images,
    Audio,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct KeepLoadedParams {
    /// Which tab: "chat", "images" or "audio". Leave out to only read the values.
    pub tab: Option<KeepTab>,
    /// Minutes without use before the model is unloaded; 0 keeps it until it is unloaded
    /// by hand. Needs `tab`.
    pub minutes: Option<u32>,
    /// true: the number is only for models you load yourself; the person's boxes stay as they
    /// are. With `tab` and no `minutes`, goes back to the person's number.
    pub for_me: Option<bool>,
}

/// How often a chat model with a number of the caller's own is looked at.
const LOOK: Duration = Duration::from_secs(10);

/// The numbers this server's caller chose for itself; gone when the server ends.
#[derive(Default)]
pub(crate) struct OwnKeep(Mutex<Own>);

#[derive(Default)]
struct Own {
    chat: Option<u32>,
    images: Option<u32>,
    /// Chat models the caller has loaded or asked, each watched once.
    watched: HashSet<String>,
}

impl OwnKeep {
    fn lock(&self) -> MutexGuard<'_, Own> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One chat model's idle time so far.
struct Watch {
    since: Instant,
    counters: String,
}

impl Watch {
    /// Whether the model has now sat unused for `minutes`. `reading` is the engine's "answering
    /// now" and request counters; `None` when it is not loaded or cannot be asked.
    fn due(&mut self, now: Instant, reading: Option<(bool, String)>, minutes: u32) -> bool {
        match reading {
            Some((false, counters)) if counters == self.counters => {
                minutes > 0 && now - self.since >= Duration::from_secs(u64::from(minutes) * 60)
            }
            reading => {
                self.since = now;
                self.counters = reading.map(|(_, c)| c).unwrap_or_default();
                false
            }
        }
    }
}

/// Unloads `model` once it has sat unused for the caller's number of minutes.
async fn watch(own: Arc<OwnKeep>, router: RouterClient, model: String) {
    let mut watch = Watch {
        since: Instant::now(),
        counters: String::new(),
    };
    loop {
        tokio::time::sleep(LOOK).await;
        let minutes = own.lock().chat.unwrap_or(0);
        let reading = match minutes {
            0 => None,
            _ => router.activity(&model).await.ok(),
        };
        if watch.due(Instant::now(), reading, minutes) && router.unload(&model).await.is_ok() {
            own.lock().watched.remove(&model);
            return;
        }
    }
}

impl SlimServer {
    /// Called when the caller loads or asks a chat model, so its own number can apply.
    pub(crate) fn used_by_caller(&self, model: &str) {
        if model.is_empty() || !self.own_keep.lock().watched.insert(model.to_owned()) {
            return;
        }
        match self.router() {
            Ok(router) => {
                tokio::spawn(watch(self.own_keep.clone(), router, model.to_owned()));
            }
            Err(_) => {
                self.own_keep.lock().watched.remove(model);
            }
        }
    }

    async fn set_own(&self, tab: KeepTab, minutes: Option<u32>) -> Result<(), String> {
        match tab {
            KeepTab::Chat => self.own_keep.lock().chat = minutes,
            KeepTab::Images => {
                let Some(runtime) = &self.images else {
                    return Err("Images is not available in this server.".to_owned());
                };
                runtime.images().keep_for(minutes).await;
                self.own_keep.lock().images = minutes;
            }
            KeepTab::Audio => {
                return Err(
                    "Audio gives the graphics card back as soon as each job ends, so there is \
                     nothing to set."
                        .to_owned(),
                );
            }
        }
        Ok(())
    }
}

fn failed(text: String) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(text)])
}

#[tool_router(router = keep_loaded_router, vis = "pub(crate)")]
impl SlimServer {
    #[tool(
        description = "Choose how long a model stays loaded after its last use (0 = until unloaded). To pick a number for the models you load yourself, give `tab` (\"chat\" or \"images\"), `minutes` and `for_me`: true; it lasts as long as this server and leaves the person's settings alone. Other programs can still take the graphics card back. Without `for_me` it reads or sets the person's own \"Keep loaded\" boxes in the desktop app: change those only if they ask. No arguments reads both.",
        annotations(
            title = "Keep models loaded",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = false
        )
    )]
    async fn keep_loaded(
        &self,
        Parameters(params): Parameters<KeepLoadedParams>,
    ) -> CallToolResult {
        let dir = self.ctx.paths.data_dir();
        let mut keep = KeepLoaded::load(dir);
        let too_long = params.minutes.is_some_and(|m| m > MAX_MINUTES);
        if too_long {
            return failed(format!("minutes can be at most {MAX_MINUTES} (a week)"));
        }
        match (params.for_me.unwrap_or(false), params.tab, params.minutes) {
            (true, Some(tab), minutes) => {
                if let Err(error) = self.set_own(tab, minutes).await {
                    return failed(error);
                }
            }
            (false, Some(tab), Some(minutes)) => {
                match tab {
                    KeepTab::Chat => keep.chat = minutes,
                    KeepTab::Images => keep.images = minutes,
                    KeepTab::Audio => keep.audio = minutes,
                }
                if let Err(error) = keep.save(dir) {
                    return failed(format!("Could not save the setting: {error}"));
                }
            }
            (_, None, None) => {}
            _ => return failed("Give both `tab` and `minutes` to set a value.".to_owned()),
        }
        let word = |minutes| match minutes {
            0 => "never unloads by itself".to_owned(),
            n => format!("unloads after {n} min without use"),
        };
        let (chat, images) = {
            let own = self.own_keep.lock();
            (own.chat, own.images)
        };
        let mine = |own: Option<u32>| own.map_or_else(|| "the same".to_owned(), word);
        let mut result = CallToolResult::success(vec![ContentBlock::text(format!(
            "The person's settings: Chat {}. Images {}. Audio {}. For what you load: Chat {}. \
             Images {}.",
            word(keep.chat),
            word(keep.images),
            word(keep.audio),
            mine(chat),
            mine(images)
        ))]);
        result.structured_content = Some(json!({
            "chat": keep.chat,
            "images": keep.images,
            "audio": keep.audio,
            "for_me": { "chat": chat, "images": images },
        }));
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_is_due_only_after_sitting_unused_that_long() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let idle = |counters: &str| Some((false, counters.to_owned()));
        let mut watch = Watch {
            since: start,
            counters: String::new(),
        };
        assert!(!watch.due(at(10), idle("1"), 1));
        assert!(!watch.due(at(60), idle("1"), 1));
        // Someone used it: the wait starts again.
        assert!(!watch.due(at(65), idle("2"), 1));
        assert!(!watch.due(at(124), idle("2"), 1));
        assert!(watch.due(at(125), idle("2"), 1));
        assert!(!watch.due(at(500), idle("2"), 0));
        assert!(!watch.due(at(600), Some((true, "2".into())), 1));
        assert!(!watch.due(at(900), None, 1));
    }
}
