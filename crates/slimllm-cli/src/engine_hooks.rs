//! What the desktop app runs for the engine (starting it, Length/Default/Smart, Models
//! folder).

use std::future::Future;
use std::path::PathBuf;

use anyhow::Context as _;
use slimllm_core::config::Config;
use slimllm_core::paths::AppPaths;

/// Runs engine work on a runtime of its own. The hooks run on a blocking thread that can
/// outlive the window; on the app's runtime, closing the window while the engine was still
/// starting panicked ("A Tokio 1.x context was found, but it is being shutdown"). This way
/// the work finishes and the app then exits.
fn block_on_own<F: Future>(future: F) -> anyhow::Result<F::Output> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("cannot start the async runtime")?;
    Ok(runtime.block_on(future))
}

/// What the GUI runs to keep the engine up: the same as `slimllm start` (and the MCP
/// `start_engine` tool). It loads no model; an engine already running is not an error.
pub(crate) fn start_engine_hook(config_path: Option<PathBuf>) -> slimllm_gui::StartEngineHook {
    std::sync::Arc::new(move || {
        let run = || -> anyhow::Result<()> {
            let config = Config::load(config_path.as_deref()).context("cannot load the config")?;
            let paths = AppPaths::resolve(&config)?;
            let exe = std::env::current_exe().context("cannot find the slimllm executable")?;
            block_on_own(slimllm_core::engine::control::start(
                &config,
                config_path.as_deref(),
                &paths,
                &exe,
            ))??;
            Ok(())
        };
        run().map_err(|error| format!("{error:#}"))
    })
}

/// What the GUI runs when it closes: the same as `slimllm stop`, so the engine process and
/// its model processes are gone and the video memory is free.
pub(crate) fn stop_engine_hook(config_path: Option<PathBuf>) -> slimllm_gui::StartEngineHook {
    std::sync::Arc::new(move || {
        let run = || -> anyhow::Result<()> {
            let config = Config::load(config_path.as_deref()).context("cannot load the config")?;
            let paths = AppPaths::resolve(&config)?;
            block_on_own(slimllm_core::engine::control::stop(&paths))??;
            Ok(())
        };
        run().map_err(|error| format!("{error:#}"))
    })
}

/// What the GUI's Length / Smart buttons run: save the profile to the config file, then
/// restart the background server so the model loads with it.
pub(crate) fn load_mode_hook(config_path: Option<PathBuf>) -> slimllm_gui::LoadModeHook {
    std::sync::Arc::new(move |mode| {
        let run = || -> anyhow::Result<String> {
            let path = slimllm_core::config::config_file_path(config_path.as_deref())
                .context("no config file location")?;
            slimllm_core::config::save_default_profile(&path, &mode.profile())?;
            let config = Config::load(config_path.as_deref()).context("cannot load the config")?;
            let paths = AppPaths::resolve(&config)?;
            let exe = std::env::current_exe().context("cannot find the slimllm executable")?;
            block_on_own(async {
                slimllm_core::engine::control::stop(&paths).await?;
                slimllm_core::engine::control::start(&config, config_path.as_deref(), &paths, &exe)
                    .await
            })??;
            Ok(match mode {
                slimllm_core::config::LoadMode::Length => "Length mode: longest context that fits.",
                slimllm_core::config::LoadMode::Balanced => "Default mode: 32768 context.",
                slimllm_core::config::LoadMode::Smart => {
                    "Smart mode: 8192 context, full-quality cache."
                }
            }
            .to_owned())
        };
        run().map_err(|error| format!("{error:#}"))
    })
}

/// What the GUI's "Models folder..." button runs: remember the folder, then restart the
/// background server so it lists the models in it (subfolders included).
pub(crate) fn models_folder_hook(config_path: Option<PathBuf>) -> slimllm_gui::ModelsFolderHook {
    std::sync::Arc::new(move |folder| {
        let run = || -> anyhow::Result<String> {
            let config = Config::load(config_path.as_deref()).context("cannot load the config")?;
            // Loading a new model also comes through here with the folder in use: only a
            // different folder is a choice worth remembering.
            let current = AppPaths::resolve(&config)?;
            if current.models_dir() != folder {
                current.save_models_folder(&folder)?;
            }
            // Resolve again so the new folder is used.
            let paths = AppPaths::resolve(&config)?;
            let exe = std::env::current_exe().context("cannot find the slimllm executable")?;
            let setup = slimllm_core::setup::status(&config, &paths);
            if setup.engine_program.is_some() && setup.runtime_missing.is_empty() {
                block_on_own(async {
                    slimllm_core::engine::control::stop(&paths).await?;
                    slimllm_core::engine::control::start(
                        &config,
                        config_path.as_deref(),
                        &paths,
                        &exe,
                    )
                    .await
                })??;
            }
            let count = setup.models_found;
            Ok(format!("{} - {count} model(s) found.", folder.display()))
        };
        run().map_err(|error| format!("{error:#}"))
    })
}

#[cfg(test)]
#[path = "engine_hooks_tests.rs"]
mod tests;
