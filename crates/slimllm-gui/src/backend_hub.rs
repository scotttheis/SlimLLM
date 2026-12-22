//! Model hub work for the window (design §5, §8.1, §8.7): listing, scanning, downloading,
//! cancelling, the Hugging Face connection and opening pages. Everything runs on the app's
//! runtime and reports back as `Reply::Hub`. After a finished Chat download the engine must
//! restart to see the file; that is done from `tick`, once nothing would be cut off.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use slimllm_core::download::{Cancel, Progress};
use slimllm_core::models::{Availability, Entry, Kind};
use slimllm_mcp::models_hub::{GetError, Hub};

use crate::backend::{Backend, ReplySender};
use crate::backend_setup::SetupLoader;
use crate::hub_state::{HubAction, HubReply};
use crate::state::{GuiState, Reply};

const NO_LOADER: &str = "This app does not manage the models of that engine.";

/// Hub work that outlives one action.
#[derive(Default)]
pub struct HubWork {
    /// The config file the app was started with (for folders added by a rescan).
    pub config_path: Option<PathBuf>,
    /// A Chat model arrived or was found: restart the engine when it is safe.
    pub refresh_pending: bool,
    /// The hub; its job board must survive between actions, so it is rebuilt only when no
    /// download runs.
    cache: Arc<Mutex<Option<Arc<Hub>>>>,
    /// Downloads in flight.
    active: Arc<AtomicUsize>,
    /// Set by a rescan that made the chosen model usable.
    found: Arc<AtomicBool>,
    /// The folder dialog is open.
    picking: Arc<AtomicBool>,
    /// Set when the window closes: a scan that is reading a big file would hold up the exit.
    closing: Cancel,
}

impl Drop for HubWork {
    fn drop(&mut self) {
        self.closing.cancel();
    }
}

/// What one hub task needs; cheap to clone into a task.
#[derive(Clone)]
struct Ctx {
    loader: SetupLoader,
    config_path: Option<PathBuf>,
    cache: Arc<Mutex<Option<Arc<Hub>>>>,
    active: Arc<AtomicUsize>,
    closing: Cancel,
    tx: ReplySender,
}

impl Ctx {
    /// The hub for the current config. Blocking (reads the config file). `fresh` re-reads it
    /// unless a download is running.
    fn hub(&self, fresh: bool) -> Result<Arc<Hub>, String> {
        let mut slot = self
            .cache
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(hub) = &*slot
            && (!fresh || self.active.load(Ordering::SeqCst) > 0)
        {
            return Ok(hub.clone());
        }
        let (config, paths) = (self.loader)()?;
        let hub = Arc::new(Hub::new(config, paths, self.config_path.clone()));
        *slot = Some(hub.clone());
        Ok(hub)
    }

    async fn blocking<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Self) -> T + Send + 'static,
    ) -> Result<T, String> {
        let ctx = self.clone();
        tokio::task::spawn_blocking(move || work(&ctx))
            .await
            .map_err(|error| error.to_string())
    }

    fn reply(&self, reply: HubReply) {
        self.tx.send(0, Reply::Hub(reply));
    }

    /// Sends the current list.
    async fn send_entries(&self, fresh: bool) {
        let list = self
            .blocking(move |ctx| {
                ctx.hub(fresh).map(|hub| {
                    let entries = hub.list(None);
                    (entries, hub.gpu_vram_mib())
                })
            })
            .await
            .and_then(|list| list);
        let (result, gpu_vram_mib) = match list {
            Ok((entries, vram_mib)) => (Ok(entries), vram_mib),
            Err(error) => (Err(error), None),
        };
        self.reply(HubReply::Entries {
            available: true,
            gpu_vram_mib,
            result,
        });
    }
}

impl Backend {
    fn hub_ctx(&self) -> Option<Ctx> {
        Some(Ctx {
            loader: self.setup.loader.clone()?,
            config_path: self.hub.config_path.clone(),
            cache: self.hub.cache.clone(),
            active: self.hub.active.clone(),
            closing: self.hub.closing.clone(),
            tx: self.tx.clone(),
        })
    }

    /// Reads the lists and the sign-in state, and looks for models on the PC once.
    pub(crate) fn start_hub(&mut self, state: &mut GuiState) {
        self.hub_action(state, HubAction::Fetch);
        self.hub_action(state, HubAction::Rescan(None));
    }

    pub(super) fn hub_action(&mut self, state: &mut GuiState, action: HubAction) {
        if let HubAction::OpenUrl(url) = action {
            let tx = self.tx.clone();
            self.rt.spawn_blocking(move || {
                tx.send(
                    0,
                    Reply::Hub(HubReply::UrlOpened(crate::open_page::open_page(&url))),
                );
            });
            return;
        }
        let Some(ctx) = self.hub_ctx() else {
            no_loader(state, action);
            return;
        };
        match action {
            HubAction::Fetch => {
                let status = ctx.clone();
                self.rt
                    .spawn(async move { status.send_entries(true).await });
                let ctx = ctx.clone();
                self.rt.spawn(async move { hf_status(&ctx).await });
            }
            HubAction::Rescan(folder) => {
                let chosen = state.settings.model.clone();
                let found = self.hub.found.clone();
                self.rt.spawn(rescan(ctx, folder, chosen, found));
            }
            HubAction::PickFolder => {
                // One dialog at a time.
                if self.hub.picking.swap(true, Ordering::SeqCst) {
                    return;
                }
                let chosen = state.settings.model.clone();
                let (found, picking) = (self.hub.found.clone(), self.hub.picking.clone());
                let start = self.models_folder.clone().unwrap_or_default();
                self.rt.spawn(async move {
                    let folder = ctx
                        .blocking(move |_| crate::folder_dialog::pick_folder(&start))
                        .await;
                    picking.store(false, Ordering::SeqCst);
                    if let Ok(Some(folder)) = folder {
                        rescan(ctx, Some(folder), chosen, found).await;
                    }
                });
            }
            HubAction::Get(id) => {
                // Shown (and stoppable) from the first moment, also while it waits its turn.
                if state.hub.downloading.contains_key(&id) {
                    return;
                }
                state.hub.downloading.insert(id.clone(), (0, 0));
                self.hub.active.fetch_add(1, Ordering::SeqCst);
                self.rt.spawn(get(ctx, id));
            }
            HubAction::Cancel(id) => {
                let cancelled = self
                    .hub
                    .cache
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .as_ref()
                    .is_some_and(|hub| hub.cancel(&id));
                state.hub.on_reply(HubReply::Cancelled { id, cancelled });
            }
            HubAction::HfConnect(token) => {
                let token = token.into_inner();
                self.rt.spawn(hf_connect(ctx, token));
            }
            HubAction::HfDisconnect => {
                self.rt.spawn(hf_disconnect(ctx));
            }
            HubAction::OpenUrl(_) => {}
        }
    }

    /// Notes what a hub reply means for the engine; the state applies the rest.
    pub(super) fn on_hub_reply(&mut self, reply: &HubReply) {
        if let HubReply::DownloadFinished {
            result: Ok(true), ..
        } = reply
        {
            self.hub.refresh_pending = true;
        }
    }

    /// Called every frame: restarts the engine for a new Chat model once that cuts nothing
    /// off. True while a restart is still waiting.
    pub(super) fn hub_tick(&mut self, state: &mut GuiState) -> bool {
        if self.hub.found.swap(false, Ordering::SeqCst) {
            self.hub.refresh_pending = true;
        }
        if state.setup.chat_engine_needs_setup() {
            return false;
        }
        if self.hub.refresh_pending && refresh_is_safe(state) {
            self.hub.refresh_pending = false;
            self.refresh_models(state);
        }
        self.hub.refresh_pending
    }
}

/// §8.1: nothing streaming, no engine start, load or unload running, no Audio lease.
fn refresh_is_safe(state: &GuiState) -> bool {
    #[cfg(feature = "audio")]
    if state.audio.lease.is_some() {
        return false;
    }
    state.streaming.is_none() && !state.engine_busy() && !state.model_list.op_running
}

/// An engine that is not the app's own has no hub: say so in the way each action reports.
fn no_loader(state: &mut GuiState, action: HubAction) {
    let reply = match action {
        HubAction::Fetch | HubAction::Rescan(_) | HubAction::PickFolder => HubReply::Entries {
            available: false,
            gpu_vram_mib: None,
            result: Ok(Vec::new()),
        },
        HubAction::Get(id) => HubReply::DownloadFinished {
            id,
            result: Err(GetError::Failed(NO_LOADER.into())),
        },
        HubAction::Cancel(id) => HubReply::Cancelled {
            id,
            cancelled: false,
        },
        HubAction::HfConnect(_) => HubReply::HfConnected(Err(NO_LOADER.into())),
        HubAction::HfDisconnect => HubReply::HfDisconnected(Err(NO_LOADER.into())),
        HubAction::OpenUrl(_) => return,
    };
    state.hub.on_reply(reply);
}

/// True when the chosen Chat model was not usable before and is now.
fn newly_ready(before: &[Entry], after: &[Entry], chosen: Option<&str>) -> bool {
    let Some(chosen) = chosen else {
        return false;
    };
    let ready = |list: &[Entry]| {
        list.iter().any(|entry| {
            entry.kind == Kind::Chat
                && entry.engine_id.as_deref() == Some(chosen)
                && entry.availability == Availability::Ready
        })
    };
    !ready(before) && ready(after)
}

async fn rescan(ctx: Ctx, folder: Option<PathBuf>, chosen: Option<String>, found: Arc<AtomicBool>) {
    let work = ctx
        .blocking(move |ctx| {
            let hub = ctx.hub(true)?;
            let vram_mib = hub.gpu_vram_mib();
            let before = hub.list(Some(Kind::Chat));
            let result = match hub.rescan_until(folder, &ctx.closing) {
                Ok(_) => {
                    let after = hub.list(None);
                    if newly_ready(&before, &after, chosen.as_deref()) {
                        found.store(true, Ordering::SeqCst);
                    }
                    Ok(after)
                }
                Err(error) => Err(error.to_string()),
            };
            Ok::<_, String>((result, vram_mib))
        })
        .await
        .and_then(|result| result);
    let (result, gpu_vram_mib) = match work {
        Ok((result, vram_mib)) => (result, vram_mib),
        Err(error) => (Err(error), None),
    };
    ctx.reply(HubReply::Entries {
        available: true,
        gpu_vram_mib,
        result,
    });
}

/// Downloads one model; progress is sent at most once per 0.2 % of the total.
async fn get(ctx: Ctx, id: String) {
    let result = match ctx.blocking(|ctx| ctx.hub(false)).await.and_then(|hub| hub) {
        Err(error) => Err(GetError::Failed(error)),
        Ok(hub) => {
            let last = AtomicU64::new(u64::MAX);
            let report = {
                let (ctx, id) = (ctx.clone(), id.clone());
                move |p: Progress| {
                    let mark = (p.bytes_done * 500).checked_div(p.bytes_total).unwrap_or(0);
                    if last.swap(mark, Ordering::Relaxed) != mark {
                        ctx.reply(HubReply::DownloadProgress {
                            id: id.clone(),
                            done: p.bytes_done,
                            total: p.bytes_total,
                        });
                    }
                }
            };
            hub.get(&id, &report).await
        }
    };
    ctx.active.fetch_sub(1, Ordering::SeqCst);
    ctx.reply(HubReply::DownloadFinished { id, result });
    // What is usable changed (and so may what needs a sign-in).
    ctx.send_entries(false).await;
}

/// Whose token is saved, if any. Offline: say nothing (the chip keeps what it showed).
async fn hf_status(ctx: &Ctx) {
    let Ok(Ok(token)) = ctx
        .blocking(|ctx| (ctx.loader)().map(|(_, paths)| slimllm_core::hf::load(paths.data_dir())))
        .await
    else {
        return;
    };
    let Some(token) = token else {
        return ctx.reply(HubReply::HfStatus(Ok(None)));
    };
    let Ok(client) = slimllm_core::setup::download_client() else {
        return;
    };
    match slimllm_core::hf::whoami(&client, &token).await {
        Ok(name) => ctx.reply(HubReply::HfStatus(Ok(Some(name)))),
        Err(slimllm_core::hf::HfError::Refused) => ctx.reply(HubReply::HfStatus(Ok(None))),
        Err(_) => {}
    }
}

/// Saves the token only after Hugging Face accepts it. The token is dropped when this ends.
async fn hf_connect(ctx: Ctx, token: String) {
    let outcome = async {
        let (_, paths) = ctx
            .blocking(|ctx| (ctx.loader)())
            .await
            .and_then(|loaded| loaded)?;
        let client = slimllm_core::setup::download_client().map_err(|e| e.to_string())?;
        slimllm_core::hf::connect(paths.data_dir(), &client, &token)
            .await
            .map_err(|e| e.to_string())
    }
    .await;
    drop(token);
    let connected = outcome.is_ok();
    ctx.reply(HubReply::HfConnected(outcome));
    if connected {
        ctx.send_entries(false).await;
    }
}

async fn hf_disconnect(ctx: Ctx) {
    let outcome = ctx
        .blocking(|ctx| {
            let (_, paths) = (ctx.loader)()?;
            slimllm_core::hf::forget(paths.data_dir())
                .map(drop)
                .map_err(|e| e.to_string())
        })
        .await
        .and_then(|result| result);
    let done = outcome.is_ok();
    ctx.reply(HubReply::HfDisconnected(outcome));
    if done {
        ctx.send_entries(false).await;
    }
}

#[cfg(test)]
#[path = "backend_hub_tests.rs"]
mod tests;
