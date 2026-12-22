//! `slimllm audio models` and `slimllm audio say`: list the speech models and speak one line
//! to a WAV file (task 9.5). On the GPU, `say` takes the GPU lease for the length of the run.

use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context as _, bail};
use clap::{Args, ValueEnum};
use slimllm_audio::engines::RealFactory;
use slimllm_audio::lease::{self as gpu, GpuProbe as _};
use slimllm_audio::manifest::Manifest;
use slimllm_audio::wavio::write_wav;
use slimllm_audio::{
    AudioDevice, AudioError, Cancel, Device, EngineFactory as _, SpeakRequest, VoiceRef,
};

use crate::Ctx;

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum DeviceArg {
    Gpu,
    Cpu,
}

#[derive(Debug, Args)]
pub struct SayArgs {
    /// The text to speak.
    pub text: String,
    /// Where to save the speech (a .wav file).
    #[arg(long)]
    pub out: PathBuf,
    /// Model id from `slimllm audio models` (default: the default model).
    #[arg(long)]
    pub model: Option<String>,
    /// A preset voice of the model, such as `af_heart` (Kokoro) or `ryan` (Qwen3-TTS).
    #[arg(long, conflicts_with_all = ["clip", "prompt"])]
    pub voice: Option<String>,
    /// Clone the voice from a .wav recording (at least 3 s), for models that can.
    #[arg(long, conflicts_with = "prompt")]
    pub clip: Option<PathBuf>,
    /// What the clip says (optional).
    #[arg(long, requires = "clip")]
    pub transcript: Option<String>,
    /// A converted voice prompt (.safetensors).
    #[arg(long)]
    pub prompt: Option<PathBuf>,
    /// Speaking speed, 0.5 to 2.0 (models without a speed control ignore it).
    #[arg(long, default_value_t = 1.0)]
    pub speed: f32,
    /// A style or voice description, for models that take one.
    #[arg(long)]
    pub style: Option<String>,
    /// Where to run: gpu (takes the GPU from Chat while it runs) or cpu. Default: `[audio] device`.
    #[arg(long, value_enum)]
    pub device: Option<DeviceArg>,
}

pub fn models(ctx: &Ctx) -> anyhow::Result<()> {
    let manifest = Manifest::built_in()?;
    let models_dir = ctx.config.audio.resolve_models_dir(ctx.paths.install_dir());
    println!("Speech models in {}:", models_dir.display());
    for spec in &manifest.models {
        let state = if RealFactory::can_run(spec) {
            RealFactory::problem_at(spec, &models_dir, ctx.paths.data_dir())
                .unwrap_or_else(|| "ready".to_owned())
        } else {
            "no engine in this build yet".to_owned()
        };
        let default = if spec.default { " (default)" } else { "" };
        println!("  {:<28} {}{default}\n      {state}", spec.id, spec.name);
    }
    Ok(())
}

pub fn say(ctx: &Ctx, args: SayArgs) -> anyhow::Result<()> {
    if !(0.5..=2.0).contains(&args.speed) {
        bail!("--speed must be between 0.5 and 2.0");
    }
    let device = match args.device {
        Some(DeviceArg::Gpu) => Device::Gpu,
        Some(DeviceArg::Cpu) => Device::Cpu,
        None => match ctx.config.audio.device {
            AudioDevice::Gpu => Device::Gpu,
            AudioDevice::Cpu => Device::Cpu,
        },
    };
    let factory = RealFactory::new_with_install_dir(ctx.paths.data_dir(), ctx.paths.install_dir());
    let installed = factory.installed(&ctx.config.audio);
    let wanted = match &args.model {
        Some(id) => id.clone(),
        None => Manifest::built_in()?
            .default_model()
            .map(|spec| spec.id.clone())
            .unwrap_or_default(),
    };
    let Some(entry) = installed.iter().find(|entry| entry.id == wanted) else {
        let ready: Vec<_> = installed.iter().map(|e| e.id.as_str()).collect();
        bail!(
            "model '{wanted}' is not ready; run `slimllm audio models` (ready: {})",
            if ready.is_empty() {
                "none".to_owned()
            } else {
                ready.join(", ")
            }
        );
    };
    let voice = voice_of(&args)?;
    let runtime = tokio::runtime::Runtime::new().context("cannot start the async runtime")?;
    let taken = if device == Device::Gpu {
        Some(runtime.block_on(take(ctx, &entry.id))?)
    } else {
        None
    };
    let result = speak(&factory, entry, device, &voice, &args);
    if let Some(taken) = taken {
        runtime.block_on(give_back(ctx, taken))?;
    }
    result
}

fn voice_of(args: &SayArgs) -> anyhow::Result<VoiceRef> {
    Ok(match (&args.voice, &args.clip, &args.prompt) {
        (Some(name), None, None) => VoiceRef::Preset(name.clone()),
        (None, Some(wav), None) => VoiceRef::Clip {
            wav: wav.clone(),
            transcript: args.transcript.clone(),
        },
        (None, None, Some(path)) => VoiceRef::Prompt(path.clone()),
        _ => bail!("give one of --voice, --clip or --prompt"),
    })
}

fn speak(
    factory: &RealFactory,
    entry: &slimllm_audio::ModelEntry,
    device: Device,
    voice: &VoiceRef,
    args: &SayArgs,
) -> anyhow::Result<()> {
    let started = Instant::now();
    let mut engine = factory
        .load(entry, device)
        .with_context(|| format!("cannot load '{}'", entry.id))?;
    println!(
        "Loaded {} in {:.1} s",
        engine.info().name,
        started.elapsed().as_secs_f32()
    );
    let request = SpeakRequest {
        text: &args.text,
        voice,
        speed: args.speed,
        style: args.style.as_deref(),
        seed: None,
    };
    let rate = engine.info().sample_rate;
    let mut samples = Vec::new();
    let started = Instant::now();
    let outcome = engine.synthesize(&request, &Cancel::new(), &mut |chunk| {
        samples.extend_from_slice(chunk);
    });
    if let Err(AudioError::UnknownVoice(name)) = &outcome {
        bail!(
            "unknown voice '{name}'; this model has: {}",
            engine.presets().join(", ")
        );
    }
    outcome.context("speech failed")?;
    let took = started.elapsed().as_secs_f32();
    let secs = samples.len() as f32 / rate as f32;
    if let Some(folder) = args.out.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(folder)
            .with_context(|| format!("cannot create {}", folder.display()))?;
    }
    write_wav(&args.out, rate, &samples)?;
    println!(
        "Saved {} ({secs:.1} s of speech in {took:.1} s, real-time factor {:.3})",
        args.out.display(),
        took / secs.max(0.001)
    );
    drop(engine);
    Ok(())
}

fn host(ctx: &Ctx) -> anyhow::Result<gpu::SlimHost> {
    Ok(gpu::SlimHost {
        config: ctx.config.clone(),
        config_path: ctx.config_path.clone(),
        paths: ctx.paths.clone(),
        exe: std::env::current_exe().context("cannot find the slimllm executable")?,
    })
}

async fn take(ctx: &Ctx, model: &str) -> anyhow::Result<gpu::TakenGpu> {
    let taken = gpu::take_gpu(&host(ctx)?, &gpu::NvidiaSmi, &ctx.paths, model).await?;
    for name in &taken.previous_models {
        println!("Chat model '{name}' was unloaded to make room.");
    }
    if let (Some(before), Some(free)) = (taken.vram_before_mb, taken.vram_free_mb) {
        println!("VRAM in use: {before} MiB -> {free} MiB");
    }
    Ok(taken)
}

async fn give_back(ctx: &Ctx, taken: gpu::TakenGpu) -> anyhow::Result<()> {
    let report = gpu::give_back(
        taken,
        &host(ctx)?,
        &gpu::NvidiaSmi,
        &gpu::TokioClock,
        &ctx.paths,
    )
    .await?;
    match gpu::NvidiaSmi.used_mb() {
        Some(mb) => println!("GPU given back (VRAM in use: {mb} MiB)."),
        None => println!("GPU given back."),
    }
    if report.engine_restarted {
        println!("The chat engine was started again. Reload your chat model in Chat.");
    }
    Ok(())
}
