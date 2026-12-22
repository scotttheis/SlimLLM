//! `slimllm setup` (task 18.1): downloads the pinned chat engine and a starter chat model, or
//! shows what is missing. The work is `slimllm_core::setup`; this prints plain progress lines.

use std::path::PathBuf;
use std::sync::Mutex;

use anyhow::Context as _;
use clap::Args;
use slimllm_core::download::{Cancel, DownloadError};
use slimllm_core::setup::{self, CudaSource, EngineSource, Step};

use crate::Ctx;

#[derive(Debug, Args)]
pub struct SetupArgs {
    /// Which starter chat model to download: small, medium, large or none. Default: the one
    /// that fits this computer's graphics card, and only when the models folder has none.
    #[arg(long, value_name = "ID")]
    model: Option<String>,
    /// Also download NVIDIA's libraries that Audio needs on the graphics card (about 0.46 GB),
    /// when they are not already on this computer.
    #[arg(long)]
    audio_gpu: bool,
    /// Also download the picture engine and any graphics libraries it needs.
    #[arg(long)]
    images: bool,
    /// Only show what is installed and what is missing.
    #[arg(long)]
    status: bool,
    /// With --status: print JSON.
    #[arg(long)]
    json: bool,
}

pub async fn setup(ctx: &Ctx, args: SetupArgs) -> anyhow::Result<()> {
    let status = setup::status(&ctx.config, &ctx.paths);
    if args.status {
        return print_status(&status, &picture_engine(ctx), args.json);
    }
    let parts = setup::parts();
    let wanted = match args.model.as_deref() {
        Some(id) if id.eq_ignore_ascii_case("none") => None,
        Some(id) => Some(parts.model(id).with_context(|| {
            let ids: Vec<&str> = parts.models.iter().map(|m| m.id.as_str()).collect();
            format!(
                "unknown model '{id}'; choose one of: {}, none",
                ids.join(", ")
            )
        })?),
        None if status.models_found == 0 => parts.recommended_model(setup::gpu_total_mib()),
        None => None,
    };

    let cancel = Cancel::new();
    let on_ctrl_c = cancel.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            on_ctrl_c.cancel();
        }
    });
    let client = setup::download_client()?;
    let printer = Printer::default();
    let print = |step: Step| printer.show(&step);

    if status.engine == EngineSource::Missing {
        println!(
            "Getting the chat engine (llama.cpp {}, {}).",
            status.engine_release,
            setup::size_words(status.engine_download_bytes)
        );
        let program = setup::install_engine(
            &ctx.paths,
            parts,
            &setup::this_platform(),
            &client,
            &cancel,
            &print,
        )
        .await
        .map_err(explain)?;
        println!("Chat engine ready: {}", program.display());
    } else if let Some(program) = &status.engine_program {
        println!("Chat engine found: {}", program.display());
    }

    match wanted {
        Some(model) => {
            println!(
                "Getting the chat model {} ({}) into {}.",
                model.name,
                setup::size_words(model.bytes),
                ctx.paths.models_dir().display()
            );
            let path = setup::download_model(&ctx.paths, model, &client, &cancel, &print)
                .await
                .map_err(explain)?;
            println!("Chat model ready: {}", path.display());
        }
        None if status.models_found > 0 => println!(
            "Chat models found: {} in {}.",
            status.models_found,
            status.models_dir.display()
        ),
        None => println!("No chat model downloaded (you chose none)."),
    }
    // Images needs the same NVIDIA libraries as Audio.
    if args.audio_gpu || args.images {
        let user = if args.images { "Images" } else { "Audio" };
        audio_gpu(ctx, &status.audio_gpu, user, &cancel, &print).await?;
    }
    if args.images {
        images_engine(ctx, &cancel, &print).await?;
    }
    println!("Setup is done. Start chatting with `slimllm gui` or `slimllm tui`.");
    Ok(())
}

async fn audio_gpu(
    ctx: &Ctx,
    status: &setup::AudioGpuStatus,
    user: &str,
    cancel: &Cancel,
    print: &(dyn Fn(Step) + Send + Sync),
) -> anyhow::Result<()> {
    if status.source != CudaSource::Missing {
        println!(
            "{user} graphics card libraries: already there ({:?}).",
            status.source
        );
        return Ok(());
    }
    println!(
        "Getting NVIDIA's graphics card libraries for {user} (CUDA {}, {}).",
        status.version,
        setup::size_words(status.download_bytes)
    );
    let client = setup::download_client()?;
    let dir = setup::install_cuda(
        &ctx.paths,
        setup::parts(),
        &setup::this_platform(),
        &client,
        cancel,
        print,
    )
    .await
    .map_err(explain)?;
    println!("{user} graphics card libraries ready: {}", dir.display());
    Ok(())
}

/// The picture engine (sd-server) on this computer, as `setup --status` shows it.
struct PictureEngine {
    installed: bool,
    /// Where it is, or where setup would put it.
    folder: PathBuf,
    /// Bytes to download for it (0 when installed or when there is no download).
    download_bytes: u64,
}

fn picture_engine(ctx: &Ctx) -> PictureEngine {
    let parts = setup::parts();
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(std::path::Path::to_path_buf))
        .unwrap_or_default();
    // The same search Images uses: the configured engine, the release package's, setup's.
    let program = setup::find_image_engine(&ctx.config, &ctx.paths, parts, &exe_dir);
    let download_bytes = match program {
        Some(_) => 0,
        None => parts
            .image_engine_assets(&setup::this_platform())
            .iter()
            .map(|a| a.bytes)
            .sum(),
    };
    PictureEngine {
        installed: program.is_some(),
        folder: program
            .and_then(|p| p.parent().map(std::path::Path::to_path_buf))
            .unwrap_or_else(|| setup::image_engine_dir(&ctx.paths, parts)),
        download_bytes,
    }
}

async fn images_engine(
    ctx: &Ctx,
    cancel: &Cancel,
    print: &(dyn Fn(Step) + Send + Sync),
) -> anyhow::Result<()> {
    let engine = picture_engine(ctx);
    if engine.installed {
        println!("Picture engine: already there.");
        return Ok(());
    }
    println!(
        "Getting the picture engine ({}).",
        setup::size_words(engine.download_bytes)
    );
    let client = setup::download_client()?;
    let program = setup::install_image_engine(
        &ctx.paths,
        setup::parts(),
        &setup::this_platform(),
        &client,
        cancel,
        print,
    )
    .await
    .map_err(explain)?;
    println!("Picture engine ready: {}", program.display());
    Ok(())
}

fn explain(error: DownloadError) -> anyhow::Error {
    match error {
        DownloadError::Cancelled => {
            anyhow::anyhow!("stopped; run `slimllm setup` again to carry on where it stopped")
        }
        other => anyhow::Error::new(other),
    }
}

fn print_status(
    status: &setup::SetupStatus,
    pictures: &PictureEngine,
    json: bool,
) -> anyhow::Result<()> {
    if json {
        let mut value = serde_json::to_value(status)?;
        value["image_engine"] = serde_json::json!({
            "installed": pictures.installed,
            "folder": pictures.folder,
            "download_bytes": pictures.download_bytes,
        });
        println!("{}", serde_json::to_string_pretty(&value)?);
        return Ok(());
    }
    match (&status.engine, &status.engine_program) {
        (EngineSource::Missing, _) if status.engine_download_available => println!(
            "Chat engine: missing ({} to download, llama.cpp {})",
            setup::size_words(status.engine_download_bytes),
            status.engine_release
        ),
        (EngineSource::Missing, _) => println!(
            "Chat engine: missing (no ready-made download for this computer; set [engine] command)"
        ),
        (source, Some(program)) => println!("Chat engine: {} ({source:?})", program.display()),
        (_, None) => println!("Chat engine: found"),
    }
    println!(
        "Chat models: {} in {}",
        status.models_found,
        status.models_dir.display()
    );
    if let Some(help) = setup::runtime_help(&status.runtime_missing) {
        println!("{help}");
    }
    let folder = pictures.folder.display();
    if pictures.installed {
        println!("Picture engine: installed in {folder}");
    } else if pictures.download_bytes > 0 {
        println!(
            "Picture engine: missing; `slimllm setup --images` gets it ({}) into {folder}",
            setup::size_words(pictures.download_bytes)
        );
    } else {
        println!("Picture engine: missing (no ready-made download for this computer; {folder})");
    }
    let gpu = &status.audio_gpu;
    match gpu.source {
        CudaSource::Installed => println!("Audio on the graphics card: ready (installed by setup)"),
        CudaSource::Found => println!("Audio on the graphics card: ready"),
        CudaSource::Missing if gpu.download_available => println!(
            "Audio on the graphics card: needs NVIDIA's libraries ({}); `slimllm setup \
             --audio-gpu` gets them ({}). Audio on the CPU works without them.",
            gpu.missing.join(", "),
            setup::size_words(gpu.download_bytes)
        ),
        CudaSource::Missing => println!(
            "Audio on the graphics card: needs NVIDIA's CUDA {} libraries ({}); install the \
             CUDA toolkit. Audio on the CPU works without them.",
            gpu.version,
            gpu.missing.join(", ")
        ),
    }
    println!(
        "{}",
        if status.needs_setup {
            "Run `slimllm setup` to get what is missing."
        } else {
            "Nothing is missing."
        }
    );
    Ok(())
}

/// Prints a progress line when the stage changes or every 5 percent, not on every chunk.
#[derive(Default)]
struct Printer {
    last: Mutex<Option<(setup::Stage, u64)>>,
}

impl Printer {
    fn show(&self, step: &Step) {
        let p = &step.progress;
        let percent = (p.bytes_done * 100).checked_div(p.bytes_total).unwrap_or(0);
        let bucket = percent / 5;
        let Ok(mut last) = self.last.lock() else {
            return;
        };
        if *last == Some((step.stage, bucket)) {
            return;
        }
        *last = Some((step.stage, bucket));
        eprintln!("  {} ({percent}%)", step.words());
    }
}
