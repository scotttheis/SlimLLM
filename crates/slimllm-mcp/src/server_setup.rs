//! First-run setup over MCP (task 18.1, Rule 17): what is missing, downloading the pinned chat
//! engine and a starter chat model in the background, and stopping that download. The work is
//! `slimllm_core::setup`, the same code as `slimllm setup` and the desktop app's first-run
//! screen.

use std::sync::{Arc, Mutex, PoisonError};

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::schemars::{self, JsonSchema};
use rmcp::{tool, tool_router};
use serde::Deserialize;
use serde_json::{Value, json};
use slimllm_core::download::{Cancel, DownloadError};
use slimllm_core::setup::{self, CudaSource, EngineSource, Step};

use crate::server::SlimServer;

/// The one setup job that may run at a time, and the result of the last one.
#[derive(Default)]
pub(crate) struct SetupSlot {
    running: Option<Cancel>,
    model: Option<String>,
    step: Option<Step>,
    last: Option<String>,
}

pub(crate) type SharedSetup = Arc<Mutex<SetupSlot>>;

/// Whether setup_install is downloading starter model `id` right now.
pub(crate) fn downloading_model(slot: &SharedSetup, id: &str) -> bool {
    let slot = lock(slot);
    slot.running.is_some() && slot.model.as_deref() == Some(id)
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetupInstallParams {
    /// Download the chat engine when it is missing (default true). An engine that is already
    /// there is never replaced.
    pub engine: Option<bool>,
    /// Starter chat model id from setup_status `models` (small, medium or large), or "none".
    /// Default: the recommended one, and only when the models folder has no chat model.
    pub model: Option<String>,
    /// Also download NVIDIA's libraries Audio needs on the graphics card (about 0.46 GB) when
    /// setup_status `status.audio_gpu.source` is "missing" (default false). Audio on the CPU
    /// works without them.
    pub audio_gpu: Option<bool>,
    /// Also download the picture engine Images needs (about 0.4 GB download, 0.6 GB on disk)
    /// when setup_status `image_engine.installed` is false (default false).
    pub image_engine: Option<bool>,
}

/// Where Images' engine program is, what it would cost to get it, and what else is ready.
fn image_engine_json(
    config: &slimllm_core::config::Config,
    paths: &slimllm_core::paths::AppPaths,
    ready: Option<(bool, bool)>,
) -> Value {
    let parts = setup::parts();
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(std::path::Path::to_path_buf))
        .unwrap_or_default();
    let program = setup::find_image_engine(config, paths, parts, &exe_dir);
    let assets = parts.image_engine_assets(&setup::this_platform());
    let bytes: u64 = assets.iter().map(|a| a.bytes).sum();
    let installed = program.is_some();
    json!({
        "installed": installed,
        "program": program.map(|p| p.display().to_string()),
        "download_bytes": if installed { 0 } else { bytes },
        "available": !assets.is_empty(),
        "ready": ready.map(|(model, cuda)| json!({"model": model, "cuda": cuda})),
    })
}

fn error(message: impl std::fmt::Display) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(message.to_string())])
}

fn success(message: impl Into<String>, value: Value) -> CallToolResult {
    let mut result = CallToolResult::success(vec![ContentBlock::text(message)]);
    result.structured_content = Some(value);
    result
}

fn lock(slot: &SharedSetup) -> std::sync::MutexGuard<'_, SetupSlot> {
    slot.lock().unwrap_or_else(PoisonError::into_inner)
}

#[tool_router(router = setup_router, vis = "pub(crate)")]
impl SlimServer {
    #[tool(
        description = "Show what SlimLLM still needs to chat on this computer: whether the chat engine (llama-server) is installed or found, how many chat models are in the models folder, the starter models setup_install can download (size, what they suit, which one fits this graphics card) and a running setup download with its progress in plain words. Use it when the engine will not start or no model is listed.",
        annotations(title = "Setup status", read_only_hint = true, open_world_hint = false)
    )]
    async fn setup_status(&self) -> CallToolResult {
        let status = setup::status(&self.ctx.config, &self.ctx.paths);
        let parts = setup::parts();
        let vram = setup::gpu_total_mib();
        let recommended = parts.recommended_model(vram).map(|m| m.id.clone());
        let slot = lock(&self.setup);
        let mut message = if slot.running.is_some() {
            slot.step
                .as_ref()
                .map_or_else(|| "Setup is starting.".to_owned(), Step::words)
        } else if status.needs_setup {
            "Something is missing; setup_install can download it.".to_owned()
        } else {
            "Nothing is missing.".to_owned()
        };
        if let Some(help) = setup::runtime_help(&status.runtime_missing) {
            message = format!("{message} {help}");
        }
        if status.audio_gpu.source == CudaSource::Missing && status.audio_gpu.download_available {
            message = format!(
                "{message} Audio on the graphics card needs NVIDIA's libraries ({}); \
                 setup_install with audio_gpu=true gets them ({}).",
                status.audio_gpu.missing.join(", "),
                setup::size_words(status.audio_gpu.download_bytes)
            );
        }
        success(
            message,
            json!({
                "status": status,
                "gpu_memory_mib": vram,
                "recommended_model": recommended,
                "models": parts.models,
                "running": slot.running.is_some(),
                "progress": slot.step,
                "progress_words": slot.step.as_ref().map(Step::words),
                "last_result": slot.last,
                "image_engine": image_engine_json(&self.ctx.config, &self.ctx.paths, self.images.as_ref().map(|r| { let ready = r.images().ready(); (ready.model, ready.cuda) })),
            }),
        )
    }

    #[tool(
        description = "Download what SlimLLM needs to chat, in the background: the pinned chat engine for this computer when it is missing and a starter chat model into the models folder. With audio_gpu=true, download Audio's separate graphics libraries on platforms that need them. With image_engine=true, download the picture engine. See setup_status for availability and download sizes. Every file is resumed after an interruption and checked by size and SHA-256; nothing that is already there is replaced. Ask the user first, naming the sizes from setup_status. Follow with setup_status; stop with setup_cancel.",
        annotations(
            title = "Download engine and starter model",
            read_only_hint = false,
            destructive_hint = false,
            idempotent_hint = true,
            open_world_hint = true
        )
    )]
    pub(crate) async fn setup_install(
        &self,
        Parameters(params): Parameters<SetupInstallParams>,
    ) -> CallToolResult {
        let parts = setup::parts();
        let status = setup::status(&self.ctx.config, &self.ctx.paths);
        let model = match params.model.as_deref() {
            Some(id) if id.eq_ignore_ascii_case("none") => None,
            Some(id) => match parts.model(id) {
                Some(model) => Some(model.clone()),
                None => {
                    return error(format!(
                        "Unknown starter model '{id}'; see setup_status `models`, or use none."
                    ));
                }
            },
            None if status.models_found == 0 => {
                parts.recommended_model(setup::gpu_total_mib()).cloned()
            }
            None => None,
        };
        let engine = params.engine.unwrap_or(true) && status.engine == EngineSource::Missing;
        if engine && !status.engine_download_available {
            return error(format!(
                "There is no ready-made engine download for this computer ({}). Set [engine] \
                 command to a llama-server you built or downloaded.",
                setup::this_platform()
            ));
        }
        let audio_gpu =
            params.audio_gpu.unwrap_or(false) && status.audio_gpu.source == CudaSource::Missing;
        let image_bytes = match image_engine_bytes(
            &self.ctx.config,
            &self.ctx.paths,
            params.image_engine.unwrap_or(false),
        ) {
            Ok(bytes) => bytes,
            Err(message) => return error(message),
        };
        let image_engine = image_bytes.is_some();
        if audio_gpu && !status.audio_gpu.download_available {
            return error(format!(
                "There is no download of NVIDIA's CUDA libraries for this computer ({}); \
                 install the NVIDIA CUDA Toolkit {} or use Audio on the CPU.",
                setup::this_platform(),
                status.audio_gpu.version
            ));
        }
        if !engine && model.is_none() && !audio_gpu && !image_engine {
            return success(
                "Nothing to download.",
                json!({"engine": false, "model": Value::Null, "audio_gpu": false, "image_engine": false, "status": status}),
            );
        }
        if let Some(model) = &model
            && self.hub_is_downloading(&model.id)
        {
            return error(format!(
                "{} is downloading through models_get; wait or call models_cancel.",
                model.id
            ));
        }
        let cancel = Cancel::new();
        {
            let mut slot = lock(&self.setup);
            if slot.running.is_some() {
                return error("A setup download is running; wait or call setup_cancel.");
            }
            slot.running = Some(cancel.clone());
            slot.model = model.as_ref().map(|m| m.id.clone());
            slot.step = None;
        }
        let shared = Arc::clone(&self.setup);
        let paths = self.ctx.paths.clone();
        let job_model = model.clone();
        tokio::spawn(async move {
            let report = {
                let shared = Arc::clone(&shared);
                move |step: Step| lock(&shared).step = Some(step)
            };
            let job = Job {
                engine,
                model: job_model.as_ref(),
                audio_gpu,
                image_engine,
            };
            let result = run_job(&paths, job, &cancel, &report).await;
            let mut slot = lock(&shared);
            slot.running = None;
            slot.last = Some(match result {
                Ok(text) => text,
                Err(DownloadError::Cancelled) => {
                    "Stopped; setup_install again carries on where it stopped.".to_owned()
                }
                Err(e) => format!("Failed: {e}"),
            });
        });
        let model_id = model.as_ref().map(|m| m.id.clone());
        let bytes = if engine {
            status.engine_download_bytes
        } else {
            0
        } + model.as_ref().map_or(0, |m| m.bytes)
            + if audio_gpu {
                status.audio_gpu.download_bytes
            } else {
                0
            }
            + image_bytes.unwrap_or(0);
        success(
            format!(
                "Setup download started ({}). Use setup_status to follow it.",
                setup::size_words(bytes)
            ),
            json!({"engine": engine, "model": model_id, "audio_gpu": audio_gpu, "image_engine": image_engine, "bytes": bytes}),
        )
    }

    #[tool(
        description = "Stop the running setup download. The partial file is kept, so setup_install continues where it stopped.",
        annotations(
            title = "Cancel setup download",
            read_only_hint = false,
            destructive_hint = false,
            open_world_hint = false
        )
    )]
    async fn setup_cancel(&self) -> CallToolResult {
        let slot = lock(&self.setup);
        match &slot.running {
            Some(cancel) => {
                cancel.cancel();
                success("Stopping the setup download.", json!({"stopping": true}))
            }
            None => success(
                "No setup download is running; nothing to stop.",
                json!({"stopping": false}),
            ),
        }
    }
}

/// What one setup_install job fetches.
struct Job<'a> {
    engine: bool,
    model: Option<&'a setup::StarterModel>,
    audio_gpu: bool,
    image_engine: bool,
}

async fn run_job(
    paths: &slimllm_core::paths::AppPaths,
    job: Job<'_>,
    cancel: &Cancel,
    report: &(dyn Fn(Step) + Send + Sync),
) -> Result<String, DownloadError> {
    let Job {
        engine,
        model,
        audio_gpu,
        image_engine,
    } = job;
    let client = setup::download_client()?;
    let mut done = Vec::new();
    if engine {
        let program = setup::install_engine(
            paths,
            setup::parts(),
            &setup::this_platform(),
            &client,
            cancel,
            report,
        )
        .await?;
        done.push(format!("chat engine installed: {}", program.display()));
    }
    if let Some(model) = model {
        let path = setup::download_model(paths, model, &client, cancel, report).await?;
        done.push(format!("chat model ready: {}", path.display()));
    }
    if image_engine {
        let program = setup::install_image_engine(
            paths,
            setup::parts(),
            &setup::this_platform(),
            &client,
            cancel,
            report,
        )
        .await?;
        done.push(format!("picture engine installed: {}", program.display()));
    }
    if audio_gpu {
        let dir = setup::install_cuda(
            paths,
            setup::parts(),
            &setup::this_platform(),
            &client,
            cancel,
            report,
        )
        .await?;
        done.push(format!(
            "Audio's graphics card libraries installed: {}",
            dir.display()
        ));
    }
    Ok(format!("Done; {}.", done.join("; ")))
}

/// Test hook: shows a setup download of starter model `id` as running.
#[cfg(test)]
pub(crate) fn pretend_downloading(slot: &SharedSetup, id: &str) {
    let mut slot = lock(slot);
    slot.running = Some(Cancel::new());
    slot.model = Some(id.to_owned());
}

/// What `image_engine=true` would download: `None` when not asked for or already there, an
/// error when this computer has no download.
fn image_engine_bytes(
    config: &slimllm_core::config::Config,
    paths: &slimllm_core::paths::AppPaths,
    asked: bool,
) -> Result<Option<u64>, String> {
    if !asked {
        return Ok(None);
    }
    let info = image_engine_json(config, paths, None);
    if info["installed"] == true {
        return Ok(None);
    }
    if info["available"] != true {
        return Err(format!(
            "There is no ready-made picture engine download for this computer ({}); set [images] \
             engine to an sd-server you built.",
            setup::this_platform()
        ));
    }
    Ok(Some(info["download_bytes"].as_u64().unwrap_or(0)))
}
