//! Router model list and operation work (kept off the window thread).

use slimllm_core::chat::{ChatRequest, default_model};
use slimllm_core::client::ClientSettings;
use slimllm_core::engine::RouterClient;
use slimllm_core::models::Availability;
use slimllm_core::{Error, Result};
use std::time::Instant;

use crate::backend::Backend;
use crate::models::{is_active, is_loaded};
use crate::state::{GuiState, Reply};

/// Resolve automatic selections against the live router before sending the request.
pub(crate) async fn select_chat_model(
    settings: &ClientSettings,
    request: &mut ChatRequest,
    keep_selection: bool,
) -> Result<Option<String>> {
    if keep_selection && request.model.is_some() {
        return Ok(None);
    }
    let router = RouterClient::new(settings.base_url.clone(), settings.api_key.clone())?;
    let models = match router.models().await {
        Ok(models) => models,
        // A configured model still works with servers that have no router endpoint.
        Err(_) if request.model.is_some() => return Ok(None),
        Err(error) => return Err(error),
    };
    let selected = request.model.as_deref();
    let active = models
        .iter()
        .find(|m| Some(m.id.as_str()) == selected && is_active(m.status.as_deref()))
        .or_else(|| models.iter().find(|m| is_loaded(m)));
    let model = active
        .map(|m| m.id.clone())
        .or_else(|| request.model.clone())
        .or_else(|| default_model(&models))
        .ok_or_else(|| {
            Error::Message("the server lists no models; put .gguf files in models_dir".into())
        })?;
    if selected == Some(model.as_str()) {
        return Ok(None);
    }
    request.model = Some(model.clone());
    Ok(Some(model))
}

impl Backend {
    /// Starts a `GET /models` fetch unless one is running; the result arrives as
    /// `Reply::Models`.
    pub(super) fn fetch_models(&mut self, state: &mut GuiState) {
        self.start_models_fetch(state, false);
    }

    /// The window's own repeated refresh; nothing shows it (see `ModelList::background`).
    pub(super) fn poll_models(&mut self, state: &mut GuiState) {
        self.start_models_fetch(state, true);
    }

    fn start_models_fetch(&mut self, state: &mut GuiState, background: bool) {
        if self
            .models_task
            .as_ref()
            .is_some_and(|task| !task.is_finished())
        {
            // A fetch someone asked for shows the one already running.
            state.model_list.background &= background;
            return;
        }
        state.model_list.fetching = true;
        state.model_list.background = background;
        self.models_at = Some(Instant::now());
        let (router, tx) = (self.router.clone(), self.tx.clone());
        self.models_task = Some(self.rt.spawn(async move {
            let result = router.models().await.map_err(|error| error.to_string());
            tx.send(0, Reply::Models(result));
        }));
    }

    pub(super) fn load_model(&mut self, state: &mut GuiState, model: String) {
        let needs_refresh = self.setup.loader.is_some()
            && self.models_folder_hook.is_some()
            && state.hub.available
            && state
                .hub
                .chat_entry(&model)
                .is_some_and(|entry| entry.availability == Availability::Ready)
            && !state
                .model_list
                .models
                .iter()
                .any(|entry| entry.id == model);
        if !needs_refresh {
            self.model_op(true, model);
        } else if state.streaming.is_some() || state.engine_busy() {
            state.on_model_op(
                true,
                &model,
                Err("Wait for the current request before refreshing the model list.".into()),
            );
        } else {
            self.refresh_local_models(state, Some(model));
        }
    }

    /// Rebuilds the model list, restarting the engine when the app owns it. The folder is
    /// read from the config now, not kept from the start of the app (design §8.1).
    pub(super) fn refresh_models(&mut self, state: &mut GuiState) {
        self.refresh_local_models(state, None);
    }

    fn refresh_local_models(&mut self, state: &mut GuiState, load: Option<String>) {
        let (Some(hook), loader, start_folder) = (
            self.models_folder_hook.clone(),
            self.setup.loader.clone(),
            self.models_folder.clone(),
        ) else {
            self.fetch_models(state);
            return;
        };
        if loader.is_none() && start_folder.is_none() {
            self.fetch_models(state);
            return;
        }
        // Keeps the app from starting the engine in the middle of this restart.
        state.model_list.folder_busy = true;
        let (tx, router) = (self.tx.clone(), self.router.clone());
        self.rt.spawn(async move {
            let work = move || {
                let current = loader
                    .and_then(|load| load().ok())
                    .map(|(_, paths)| paths.models_dir().to_path_buf());
                let folder = current.or(start_folder);
                folder.map_or_else(
                    || Err("no models folder is set".to_owned()),
                    |folder| hook(folder),
                )
            };
            let already_listed = if let Some(model) = &load {
                router
                    .models()
                    .await
                    .is_ok_and(|models| models.iter().any(|entry| &entry.id == model))
            } else {
                false
            };
            let outcome = if already_listed {
                Ok(None)
            } else {
                tokio::task::spawn_blocking(work)
                    .await
                    .map_err(|error| error.to_string())
                    .and_then(|result| result.map(Some))
            };

            if let Some(model) = load {
                let (note, result) = match outcome {
                    Ok(note) => (
                        note,
                        router.load(&model).await.map_err(|error| error.to_string()),
                    ),
                    Err(error) => (None, Err(error)),
                };
                tx.send(0, Reply::ModelsFolder(Ok(note)));
                tx.send(
                    0,
                    Reply::ModelOp {
                        load: true,
                        model,
                        result,
                    },
                );
            } else {
                tx.send(0, Reply::ModelsFolder(outcome));
            }
            let list = router.models().await.map_err(|error| error.to_string());
            tx.send(0, Reply::Models(list));
        });
    }

    /// Shows the folder dialog, saves the choice and refreshes the list.
    pub(super) fn pick_models_folder(&mut self) {
        let (tx, router) = (self.tx.clone(), self.router.clone());
        let Some(hook) = self.models_folder_hook.clone() else {
            tx.send(
                0,
                Reply::ModelsFolder(Err("this app does not run the engine".into())),
            );
            return;
        };
        let start = self.models_folder.clone().unwrap_or_default();
        self.rt.spawn(async move {
            let work = tokio::task::spawn_blocking(move || {
                let Some(folder) = crate::folder_dialog::pick_folder(&start) else {
                    return Ok(None);
                };
                hook(folder).map(Some)
            })
            .await;
            match work {
                Ok(Ok(message)) => {
                    tx.send(0, Reply::ModelsFolder(Ok(message)));
                    let list = router.models().await.map_err(|error| error.to_string());
                    tx.send(0, Reply::Models(list));
                }
                Ok(Err(error)) => {
                    tx.send(0, Reply::ModelsFolder(Err(error)));
                }
                Err(error) => {
                    tx.send(0, Reply::ModelsFolder(Err(error.to_string())));
                }
            }
        });
    }

    /// Restarts the engine for a load mode, then loads the selected model again.
    pub(super) fn set_load_mode(&mut self, mode: crate::LoadMode, model: Option<String>) {
        let (tx, router) = (self.tx.clone(), self.router.clone());
        let Some(hook) = self.load_mode_hook.clone() else {
            tx.send(
                0,
                Reply::ModelsFolder(Err("this app does not run the engine".into())),
            );
            return;
        };
        self.rt.spawn(async move {
            match tokio::task::spawn_blocking(move || hook(mode)).await {
                Ok(Ok(message)) => {
                    tx.send(0, Reply::ModelsFolder(Ok(Some(message))));
                    if let Some(model) = model {
                        let result = router.load(&model).await;
                        let failed = result.is_err();
                        tx.send(
                            0,
                            Reply::ModelOp {
                                load: true,
                                model,
                                result: result.map_err(|error| error.to_string()),
                            },
                        );
                        if failed {
                            return;
                        }
                    }
                    let list = router.models().await.map_err(|error| error.to_string());
                    tx.send(0, Reply::Models(list));
                }
                Ok(Err(error)) => {
                    tx.send(0, Reply::ModelsFolder(Err(error)));
                }
                Err(error) => {
                    tx.send(0, Reply::ModelsFolder(Err(error.to_string())));
                }
            }
        });
    }

    /// Opens the full-access terminal chat in its own window.
    pub(super) fn open_cli(&mut self, model: Option<String>, agents: Option<std::path::PathBuf>) {
        let tx = self.tx.clone();
        let Some(hook) = self.open_cli_hook.clone() else {
            return;
        };
        self.rt
            .spawn_blocking(move || tx.send(0, Reply::CliOpened(hook(model, agents))));
    }

    /// Loads or unloads a model, then reads the router's current list.
    pub(super) fn model_op(&mut self, load: bool, model: String) {
        let (router, tx) = (self.router.clone(), self.tx.clone());
        self.rt.spawn(async move {
            let result = if load {
                router.load(&model).await
            } else {
                router.unload(&model).await
            };
            let failed = result.is_err();
            // The router answers before the model's process has ended (1-3 s). Wait for
            // that, or the list read below still says "loaded" and nothing asks again.
            if !load && !failed {
                wait_until_unloaded(&router, &model).await;
            }
            tx.send(
                0,
                Reply::ModelOp {
                    load,
                    model,
                    result: result.map_err(|error| error.to_string()),
                },
            );
            if !failed {
                let list = router.models().await.map_err(|error| error.to_string());
                tx.send(0, Reply::Models(list));
            }
        });
    }
}

/// Polls until the router no longer reports `model` as loaded, for at most 15 s.
async fn wait_until_unloaded(router: &RouterClient, model: &str) {
    for _ in 0..150 {
        let Ok(models) = router.models().await else {
            return;
        };
        let busy = models
            .iter()
            .any(|m| m.id == model && matches!(m.status.as_deref(), Some("loaded" | "loading")));
        if !busy {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}
