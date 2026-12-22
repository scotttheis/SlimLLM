//! Command-line application logic for SlimLLM.

#[cfg(feature = "audio")]
mod audio_cmd;
#[cfg(feature = "audio")]
mod audio_export;
#[cfg(feature = "audio")]
mod audio_say;
mod bench;
mod chat;
mod control;
mod doctor;
mod engine_hooks;
mod full_access;
mod hf_cmd;
mod image_cmd;
mod logging;
mod mcp;
mod mcp_client;
mod models;
mod serve;
mod setup;
mod token;
#[cfg(feature = "voice")]
mod voice_cmd;

use std::path::{Path, PathBuf};

use anyhow::Context as _;
use clap::{Parser, Subcommand};
use engine_hooks::{load_mode_hook, models_folder_hook, start_engine_hook, stop_engine_hook};
use slimllm_core::client::{ClientOverrides, resolve_client};
use slimllm_core::config::Config;
use slimllm_core::paths::AppPaths;

#[derive(Debug, Parser)]
#[command(
    name = "slimllm",
    version,
    about = "A local GGUF model server and terminal client.",
    long_about = None
)]
struct Cli {
    /// Config file (default: SLIMLLM_CONFIG, then the platform config folder).
    #[arg(long, global = true, value_name = "FILE")]
    config: Option<PathBuf>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Run llama-server in this terminal until Ctrl-C.
    Serve,
    /// Start llama-server in the background.
    Start,
    /// Stop the background (or foreground) server.
    Stop,
    /// Show whether the server runs, its address and the loaded model.
    Status,
    /// List models (from the running server, else from the models folder); `list`, `scan`, `get`.
    Models(models::ModelsArgs),
    /// Hugging Face sign-in for gated models: `status`, `connect`, `disconnect`.
    Hf {
        #[command(subcommand)]
        command: hf_cmd::HfCommand,
    },
    /// Manage API keys (needed for remote access).
    Token {
        #[command(subcommand)]
        command: token::TokenCommand,
    },
    /// Open the terminal chat client.
    Tui {
        #[command(flatten)]
        client: chat::ClientArgs,
        #[command(flatten)]
        access: full_access::FullAccessArgs,
    },
    /// Open the desktop chat app (same connection options as `tui`).
    Gui {
        #[command(flatten)]
        client: chat::ClientArgs,
    },
    /// Ask one question; the answer streams to standard output.
    Chat(chat::ChatArgs),
    /// Check config, models, engine program, GPU, folders, port, keys and MCP servers.
    Doctor {
        /// Check Audio model files by size only, without reading them for their SHA-256
        /// (seconds instead of minutes on large models).
        #[arg(long)]
        quick: bool,
    },
    /// Send N short requests and print latency and tokens per second.
    Bench(bench::BenchArgs),
    /// Download the chat engine and a starter chat model, or show what is missing (--status).
    Setup(setup::SetupArgs),
    /// Run SlimLLM as an MCP server (stdio, or --http); `mcp list` and `mcp call` test the
    /// [[mcp]] servers SlimLLM uses.
    Mcp(mcp::McpArgs),
    /// Images: make, edit and manage pictures (`create`, `edit`, `list`, `export`, ...).
    Image(image_cmd::ImageArgs),
    /// The Audio tool: speech models, saved books and audiobook export.
    #[cfg(feature = "audio")]
    Audio(audio_cmd::AudioArgs),
    /// Voice: prepare voice files from .wav clips and list the voices.
    #[cfg(feature = "voice")]
    Voice(voice_cmd::VoiceArgs),
    /// Show the error log: crashes, failed commands and error messages from every part of SlimLLM.
    Errors {
        /// How many of the newest lines to show.
        #[arg(long, default_value_t = 60)]
        lines: usize,
    },
}

/// What every command needs: the loaded config and the resolved folders.
pub(crate) struct Ctx {
    pub config: Config,
    /// The `--config` path as given, passed on to the background server.
    pub config_path: Option<PathBuf>,
    pub paths: AppPaths,
}

pub fn run() -> std::process::ExitCode {
    // Default "warn" keeps command output clean; RUST_LOG=info shows more.
    logging::init();

    tracing::info!("SlimLLM CLI starting");
    let cli = Cli::parse();
    let Some(command) = cli.command else {
        use clap::CommandFactory as _;
        let _ = Cli::command().print_help();
        return std::process::ExitCode::SUCCESS;
    };
    match execute(command, cli.config) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            if let Some(log) = logging::error_log() {
                let args: Vec<String> = std::env::args().skip(1).collect();
                log.append(
                    "command-failed",
                    &format!("slimllm {}\nerror: {error:#}", args.join(" ")),
                );
            }
            std::process::ExitCode::FAILURE
        }
    }
}

/// Opens the error log in the configured logs folder, or in the default one when the config
/// itself cannot be read (that failure is worth recording too).
fn open_error_log(config: Option<&Config>) {
    let fallback;
    let config = match config {
        Some(config) => config,
        None => {
            fallback = Config::default();
            &fallback
        }
    };
    if let Ok(paths) = AppPaths::resolve(config) {
        logging::start_error_log(&paths.logs_dir());
    }
}

fn execute(command: Command, config_path: Option<PathBuf>) -> anyhow::Result<()> {
    let mut config = match Config::load(config_path.as_deref()) {
        Ok(config) => config,
        Err(error) => {
            open_error_log(None);
            // The log is most needed when the config is broken: show the default one.
            if let Command::Errors { lines } = command {
                eprintln!("warning: cannot load the config: {error}");
                return logging::errors_cmd(&AppPaths::resolve(&Config::default())?, lines);
            }
            return Err(anyhow::Error::new(error).context("cannot load the config"));
        }
    };
    let install_prompt = if cfg!(target_os = "windows")
        && matches!(&command, Command::Gui { .. })
        && config.paths.install_dir.is_none()
    {
        let paths = AppPaths::resolve(&config)?;
        let file = slimllm_core::config::config_file_path(config_path.as_deref());
        let program_dir = std::env::current_exe()?
            .parent()
            .map(PathBuf::from)
            .context("cannot find the app folder")?;
        let fresh =
            is_fresh_packaged_install(&config, file.as_deref(), &program_dir, paths.data_dir());
        if fresh {
            Some((
                file.context("cannot find where SlimLLM saves its settings")?,
                program_dir,
            ))
        } else {
            None
        }
    } else {
        None
    };
    if let Some((file, program_dir)) = install_prompt {
        let install_dir =
            slimllm_gui::choose_install_location(&program_dir).map_err(anyhow::Error::msg)?;
        slimllm_core::config::save_install_dir(&file, &install_dir)?;
        config.paths.install_dir = Some(install_dir);
    }
    open_error_log(Some(&config));
    let paths = AppPaths::resolve(&config)?;
    if let Command::Errors { lines } = command {
        return logging::errors_cmd(&paths, lines);
    }
    let ctx = Ctx {
        config,
        config_path,
        paths,
    };
    // Token commands run before the runtime starts: on Unix the `time` crate cannot read the
    // local time zone once other threads exist, so key dates would silently become UTC.
    if let Command::Token { command } = command {
        return token::token(&ctx, command);
    }
    // Audio commands are plain blocking work; they need no async runtime.
    #[cfg(feature = "audio")]
    let command = match command {
        Command::Audio(args) => return audio_cmd::run(&ctx, args),
        other => other,
    };
    #[cfg(feature = "voice")]
    let command = match command {
        Command::Voice(args) => return voice_cmd::run(&ctx, args),
        other => other,
    };
    let runtime = tokio::runtime::Runtime::new().context("cannot start the async runtime")?;
    // The window loop must own the main thread, so the GUI runs outside `block_on`; its
    // background work runs on the runtime's worker threads.
    if let Command::Gui { client } = command {
        return gui(&ctx, client, &runtime);
    }
    runtime.block_on(async {
        match command {
            Command::Serve => serve::serve(&ctx).await,
            Command::Start => control::start(&ctx).await,
            Command::Stop => control::stop(&ctx).await,
            Command::Status => control::status(&ctx).await,
            Command::Models(args) => models::models(&ctx, args).await,
            Command::Hf { command } => hf_cmd::hf(&ctx, command).await,
            Command::Image(args) => image_cmd::run(&ctx, args).await,
            Command::Token { .. } => unreachable!("handled before the runtime starts"),
            Command::Errors { .. } => unreachable!("handled before the runtime starts"),
            Command::Gui { .. } => unreachable!("handled before `block_on`"),
            #[cfg(feature = "audio")]
            Command::Audio(_) => unreachable!("handled before the runtime starts"),
            #[cfg(feature = "voice")]
            Command::Voice(_) => unreachable!("handled before the runtime starts"),
            Command::Chat(args) => chat::chat(&ctx, args).await,
            Command::Doctor { quick } => doctor::doctor(&ctx, quick).await,
            Command::Bench(args) => bench::bench(&ctx, args).await,
            Command::Setup(args) => setup::setup(&ctx, args).await,
            Command::Mcp(mcp::McpArgs {
                command: Some(command),
                ..
            }) => mcp_client::run(&ctx, command).await,
            Command::Mcp(args) => mcp::serve(ctx, args).await,
            Command::Tui { client, access } => {
                let local = client.url.is_none() && ctx.config.client.url.is_none();
                let overrides = ClientOverrides::from_env(client.url, client.key);
                let mut settings = resolve_client(&ctx.config, &ctx.paths, overrides)?;
                if access.model.is_some() {
                    settings.model.clone_from(&access.model);
                }
                let full_access = full_access::prepare(&ctx, &access, local).await?;
                // Log lines on stderr would be drawn over the screen; they go to a file.
                let _running = running_guard("tui");
                let log = ctx.paths.logs_dir().join("slimllm-tui.log");
                logging::to_file(&log)
                    .with_context(|| format!("cannot open '{}'", log.display()))?;
                let mcp = slimllm_tui::McpOptions {
                    entries: ctx.config.mcp.clone(),
                    logs_dir: ctx.paths.logs_dir(),
                    max_tool_rounds: ctx.config.client.max_tool_rounds.unwrap_or(
                        if full_access.is_some() {
                            full_access::TOOL_ROUNDS
                        } else {
                            slimllm_mcp::toolloop::DEFAULT_MAX_TOOL_ROUNDS
                        },
                    ),
                    max_resource_kib: ctx.config.client.max_resource_kib.unwrap_or(256),
                    full_access,
                };
                tokio::select! {
                    result = slimllm_tui::run(settings, &ctx.paths, mcp) => Ok(result?),
                    // Closing the window is a normal way to leave (chats are saved as
                    // they go), so the run marker is removed and no error is reported.
                    () = console_closed() => Ok(()),
                }
            }
        }
    })
}

fn is_fresh_packaged_install(
    config: &Config,
    config_file: Option<&Path>,
    program_dir: &Path,
    data_dir: &Path,
) -> bool {
    config.paths.install_dir.is_none()
        && program_dir.join("INSTALL.txt").is_file()
        && config_file.is_some_and(|path| !path.exists())
        && !data_dir.exists()
}

/// Resolves when the terminal window is closed (Windows) or hangs up (Unix).
async fn console_closed() {
    #[cfg(windows)]
    if let Ok(mut closed) = tokio::signal::windows::ctrl_close() {
        closed.recv().await;
        return;
    }
    #[cfg(unix)]
    if let Ok(mut hangup) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::hangup()) {
        hangup.recv().await;
        return;
    }
    std::future::pending::<()>().await;
}

/// Marks an app run so the next start can report it if it ended without a clean exit.
fn running_guard(command: &str) -> Option<slimllm_core::errlog::RunGuard> {
    logging::error_log().map(|log| log.start_run(command, &slimllm_core::engine::process::is_alive))
}

/// Reads the config again for the desktop app's first-run panel (it can change while the
/// app runs, for example a new models folder).
fn setup_loader(config_path: Option<PathBuf>) -> slimllm_gui::SetupLoader {
    std::sync::Arc::new(move || {
        let config = Config::load(config_path.as_deref()).map_err(|e| e.to_string())?;
        let paths = AppPaths::resolve(&config).map_err(|e| e.to_string())?;
        Ok((config, paths))
    })
}

/// `slimllm gui`: the desktop app. Logs go to a file (there may be no terminal).
fn gui(
    ctx: &Ctx,
    client: chat::ClientArgs,
    runtime: &tokio::runtime::Runtime,
) -> anyhow::Result<()> {
    let overrides = ClientOverrides::from_env(client.url, client.key);
    let settings = resolve_client(&ctx.config, &ctx.paths, overrides)?;
    let _running = running_guard("gui");
    let log = ctx.paths.logs_dir().join("slimllm-gui.log");
    logging::to_file(&log).with_context(|| format!("cannot open '{}'", log.display()))?;
    let options = slimllm_gui::GuiOptions {
        entries: ctx.config.mcp.clone(),
        logs_dir: ctx.paths.logs_dir(),
        max_tool_rounds: ctx
            .config
            .client
            .max_tool_rounds
            .unwrap_or(slimllm_mcp::toolloop::DEFAULT_MAX_TOOL_ROUNDS),
        change_models_folder: Some(models_folder_hook(ctx.config_path.clone())),
        apply_load_mode: Some(load_mode_hook(ctx.config_path.clone())),
        start_engine: Some(start_engine_hook(ctx.config_path.clone())),
        stop_engine: Some(stop_engine_hook(ctx.config_path.clone())),
        open_cli: Some(full_access::open_cli_hook(ctx.config_path.clone())),
        work_dir: ctx.config.client.work_dir(),
        models_folder: Some(ctx.paths.models_dir().to_path_buf()),
        setup: Some(setup_loader(ctx.config_path.clone())),
        config_path: slimllm_core::config::config_file_path(ctx.config_path.as_deref()),
        searxng_url: ctx.config.client.searxng(),
        free_search: ctx.config.client.free_search != Some(false),
        update_feed: ctx.config.updates.feed.clone(),
        image: if ctx.config.images.enabled {
            Some(slimllm_gui::image_backend::ImageOptions {
                paths: ctx.paths.clone(),
                config: ctx.config.clone(),
                config_path: ctx.config_path.clone(),
                exe: std::env::current_exe().context("cannot find the slimllm executable")?,
            })
        } else {
            None
        },
        #[cfg(feature = "audio")]
        audio: if ctx.config.audio.enabled {
            Some(audio_gui_options(ctx)?)
        } else {
            None
        },
        #[cfg(feature = "voice")]
        voice: Some(slimllm_gui::voice_backend::VoiceOptions {
            config: ctx.config.voice.clone(),
            data_dir: ctx.paths.data_dir().to_path_buf(),
            install_dir: ctx.paths.install_dir().to_path_buf(),
            factory: std::sync::Arc::new(
                slimllm_voice::engines::RealFactory::new_with_install_dir(
                    ctx.paths.data_dir(),
                    ctx.paths.install_dir(),
                ),
            ),
            config_path: slimllm_core::config::config_file_path(ctx.config_path.as_deref()),
            encoder: slimllm_voice::encoder::real_encoder(ctx.paths.data_dir()),
        }),
    };
    Ok(slimllm_gui::run(
        settings,
        &ctx.paths,
        options,
        runtime.handle().clone(),
    )?)
}

#[cfg(feature = "audio")]
fn audio_gui_options(ctx: &Ctx) -> anyhow::Result<slimllm_gui::audio_backend::AudioOptions> {
    use slimllm_audio::engines::RealFactory;
    use slimllm_audio::lease::{NvidiaSmi, SlimHost, TokioClock};

    let exe = std::env::current_exe().context("cannot find the slimllm executable")?;
    Ok(slimllm_gui::audio_backend::AudioOptions {
        config: ctx.config.audio.clone(),
        paths: ctx.paths.clone(),
        factory: std::sync::Arc::new(RealFactory::new_with_install_dir(
            ctx.paths.data_dir(),
            ctx.paths.install_dir(),
        )),
        host: std::sync::Arc::new(SlimHost {
            config: ctx.config.clone(),
            config_path: ctx.config_path.clone(),
            paths: ctx.paths.clone(),
            exe,
        }),
        probe: std::sync::Arc::new(NvidiaSmi),
        clock: std::sync::Arc::new(TokioClock),
    })
}

#[cfg(test)]
mod install_location_tests {
    use std::fs;

    use super::{Config, is_fresh_packaged_install};

    #[test]
    fn first_run_choice_is_only_for_a_fresh_packaged_install() {
        let temp = tempfile::tempdir().unwrap();
        let program_dir = temp.path().join("program");
        let data_dir = temp.path().join("data");
        let config_file = temp.path().join("config").join("slimllm.toml");
        fs::create_dir_all(&program_dir).unwrap();
        fs::write(program_dir.join("INSTALL.txt"), "packaged").unwrap();
        let mut config = Config::default();

        assert!(is_fresh_packaged_install(
            &config,
            Some(&config_file),
            &program_dir,
            &data_dir
        ));

        fs::create_dir_all(config_file.parent().unwrap()).unwrap();
        fs::write(&config_file, "config_version = 1\n").unwrap();
        assert!(!is_fresh_packaged_install(
            &config,
            Some(&config_file),
            &program_dir,
            &data_dir
        ));
        fs::remove_file(&config_file).unwrap();

        fs::create_dir_all(&data_dir).unwrap();
        assert!(!is_fresh_packaged_install(
            &config,
            Some(&config_file),
            &program_dir,
            &data_dir
        ));
        fs::remove_dir(&data_dir).unwrap();

        config.paths.install_dir = Some(temp.path().join("chosen").to_path_buf());
        assert!(!is_fresh_packaged_install(
            &config,
            Some(&config_file),
            &program_dir,
            &data_dir
        ));

        config.paths.install_dir = None;
        fs::remove_file(program_dir.join("INSTALL.txt")).unwrap();
        assert!(!is_fresh_packaged_install(
            &config,
            Some(&config_file),
            &program_dir,
            &data_dir
        ));
    }
}
