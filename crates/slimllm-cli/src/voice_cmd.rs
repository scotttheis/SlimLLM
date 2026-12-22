//! `slimllm voice ...`: prepare voice files from .wav clips and list the voices (task 8.22).
//! These are offline tools; they work even when `[voice] enabled` is false.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, bail};
use clap::{Args, Subcommand};
use slimllm_core::models::places::Places;
use slimllm_voice::encoder::PtsEncoder;
use slimllm_voice::manifest::{Manifest, model_folder};
use slimllm_voice::prepare::{self, Options, Outcome};
use slimllm_voice::tts::PocketTts;

use crate::Ctx;

#[path = "voice_cmd_devices.rs"]
mod devices;
use devices::{devices, listen, record, test_tone};

#[derive(Debug, Args)]
pub struct VoiceArgs {
    #[command(subcommand)]
    pub command: VoiceCommand,
}

#[derive(Debug, Subcommand)]
pub enum VoiceCommand {
    /// Turn .wav clips into voice files, once (needs the cloning model; see
    /// scripts/fetch-voice-models.sh --with-cloning). Give files or folders. Clips shorter than
    /// 3 s, files that are not .wav, and unusable files are skipped with a reason; the originals
    /// are never changed.
    Prepare {
        /// .wav files, or folders whose top-level .wav files are used.
        paths: Vec<PathBuf>,
        /// Voice name (only when preparing exactly one file); default is the file name.
        #[arg(long)]
        name: Option<String>,
        /// Replace voices that already exist.
        #[arg(long)]
        force: bool,
    },
    /// List the stock voices and the voices you prepared.
    List,
    /// Turn a .wav file into text (any sample rate; stereo is mixed down).
    Transcribe {
        /// Full path of the .wav file.
        wav: PathBuf,
    },
    /// Listen and print what is said, until Ctrl-C. With `[voice] input_device = "file:<wav>"`
    /// the file is played as the microphone and the command ends when it is done.
    Listen,
    /// List the microphones and speakers this PC offers, and which ones the config picks.
    Devices,
    /// Play a one-second 440 Hz tone on the configured speakers.
    TestTone,
    /// Record from the configured microphone into a 16 kHz mono .wav file.
    Record {
        /// How many seconds to record (1 to 600).
        seconds: u32,
        /// Full path of the .wav file to write.
        wav: PathBuf,
        /// Replace the file if it exists.
        #[arg(long)]
        force: bool,
    },
    /// Speak text with a voice: out loud, or into a .wav file with --out.
    Say {
        /// What to say.
        text: String,
        /// Voice name (see `voice list`); default is `[voice] voice`.
        #[arg(long)]
        voice: Option<String>,
        /// Write a .wav file instead of playing (an existing file is only replaced with --force).
        #[arg(long)]
        out: Option<PathBuf>,
        /// Replace the --out file if it exists.
        #[arg(long)]
        force: bool,
    },
}

pub fn run(ctx: &Ctx, args: VoiceArgs) -> anyhow::Result<()> {
    let data = ctx.paths.data_dir();
    let models_dir = ctx.config.voice.resolve_models_dir(ctx.paths.install_dir());
    let voices_dir = ctx.config.voice.resolve_voices_dir(data);
    let places = Places::load(data);
    match args.command {
        VoiceCommand::Prepare { paths, name, force } => {
            prepare_voices(&models_dir, &places, &voices_dir, paths, name, force)
        }
        VoiceCommand::List => list(&models_dir, &places, &voices_dir),
        VoiceCommand::Transcribe { wav } => transcribe(&models_dir, &places, &wav),
        VoiceCommand::Listen => listen(ctx, &models_dir, &places),
        VoiceCommand::Devices => devices(ctx),
        VoiceCommand::TestTone => test_tone(ctx),
        VoiceCommand::Record {
            seconds,
            wav,
            force,
        } => record(ctx, seconds, &wav, force),
        VoiceCommand::Say {
            text,
            voice,
            out,
            force,
        } => say(
            ctx,
            &model_folder("pocket-tts", &models_dir, &places),
            &voices_dir,
            &text,
            voice,
            out,
            force,
        ),
    }
}

fn prepare_voices(
    models_dir: &Path,
    places: &Places,
    voices_dir: &Path,
    paths: Vec<PathBuf>,
    name: Option<String>,
    force: bool,
) -> anyhow::Result<()> {
    if paths.is_empty() {
        bail!("give at least one .wav file or folder");
    }
    let manifest = Manifest::built_in()?;
    let revision = manifest
        .model("pocket-tts-cloning")
        .map(|m| m.source_revision.clone())
        .unwrap_or_default();
    println!("Loading the cloning model...");
    let mut encoder =
        PtsEncoder::load_from(&model_folder("pocket-tts-cloning", models_dir, places)).context(
            "cannot load the cloning model (run scripts/fetch-voice-models.sh --with-cloning)",
        )?;
    let options = Options {
        name,
        force,
        model_revision: revision,
    };
    let outcomes = prepare::prepare(&paths, voices_dir, &mut encoder, &options)?;
    let (mut made, mut kept, mut skipped) = (0, 0, 0);
    for outcome in &outcomes {
        match outcome {
            Outcome::Prepared { name } => {
                made += 1;
                println!("prepared  {name}");
            }
            Outcome::Exists { name } => {
                kept += 1;
                println!("kept      {name} (already prepared; --force replaces it)");
            }
            Outcome::Skipped { source, reason } => {
                skipped += 1;
                println!("SKIPPED   {} | {reason}", source.display());
            }
        }
    }
    println!(
        "{made} prepared, {kept} kept, {skipped} skipped -> {}",
        voices_dir.display()
    );
    Ok(())
}

fn list(models_dir: &Path, places: &Places, voices_dir: &Path) -> anyhow::Result<()> {
    let stock = model_folder("pocket-tts", models_dir, places).join("embeddings");
    println!("Stock voices ({}):", stock.display());
    for name in prepare::list_prepared(&stock) {
        println!("  {name}");
    }
    println!("Your voices ({}):", voices_dir.display());
    let mine = prepare::list_prepared(voices_dir);
    if mine.is_empty() {
        println!("  (none yet; run `slimllm voice prepare <folder>`)");
    }
    for name in mine {
        println!("  {name}");
    }
    Ok(())
}

fn say(
    ctx: &Ctx,
    model_dir: &Path,
    voices_dir: &Path,
    text: &str,
    voice: Option<String>,
    out: Option<PathBuf>,
    force: bool,
) -> anyhow::Result<()> {
    use slimllm_voice::traits::{Cancel, Tts, VoiceId};
    if let Some(path) = &out {
        if !path.is_absolute() {
            bail!("--out must be a full path");
        }
        if path.exists() && !force {
            bail!("{} exists; add --force to replace it", path.display());
        }
    }
    let config = &ctx.config.voice;
    let voice = voice.unwrap_or_else(|| config.voice.clone());
    println!("Loading the speaking model...");
    let mut tts = PocketTts::load_from(config, model_dir, voices_dir)
        .context("cannot load the speaking model (run scripts/fetch-voice-models.sh)")?;
    let rate = tts.sample_rate();
    let output = match out {
        Some(_) => None,
        None => Some(
            slimllm_voice::sound::CpalOut::new(&config.output_device)
                .context("cannot open the speakers")?,
        ),
    };
    let started = std::time::Instant::now();
    let mut first = None;
    let mut samples: Vec<f32> = Vec::new();
    let mut sink = |chunk: &[f32]| {
        first.get_or_insert_with(|| started.elapsed());
        match &output {
            Some(speakers) => {
                let _ = slimllm_voice::sound::AudioOut::play(speakers, chunk, rate);
            }
            None => samples.extend_from_slice(chunk),
        }
    };
    let result = tts.synthesize(text, &VoiceId::new(&voice), &Cancel::new(), &mut sink);
    if let Err(slimllm_voice::VoiceError::UnknownVoice(name)) = &result {
        bail!("unknown voice '{name}'; run `slimllm voice list`");
    }
    result?;
    let spent = started.elapsed();
    match (&out, &output) {
        (Some(path), _) => {
            slimllm_voice::sound::wav::write_wav(path, rate, &samples)?;
            println!(
                "wrote {} ({:.1} s of speech)",
                path.display(),
                samples.len() as f32 / rate as f32
            );
        }
        (None, Some(speakers)) => {
            while slimllm_voice::sound::AudioOut::is_playing(speakers) {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
        _ => {}
    }
    println!(
        "first audio after {:.0} ms, total {:.2} s",
        first.map_or(0.0, |d| d.as_secs_f64() * 1000.0),
        spent.as_secs_f64()
    );
    Ok(())
}

fn transcribe(models_dir: &Path, places: &Places, wav: &Path) -> anyhow::Result<()> {
    use slimllm_voice::stt::MoonshineStt;
    use slimllm_voice::traits::{Cancel, INPUT_RATE, Stt};
    if !wav.is_absolute() {
        bail!("the .wav path must be a full path");
    }
    let (pcm, rate) = slimllm_voice::sound::wav::read_wav(wav)?;
    let pcm = slimllm_voice::sound::resample::resample_mono(&pcm, rate, INPUT_RATE)?;
    println!("Loading the listening model...");
    let mut stt = MoonshineStt::load_from(&model_folder("moonshine-base-en", models_dir, places))
        .context("cannot load the listening model (run scripts/fetch-voice-models.sh)")?;
    let started = std::time::Instant::now();
    let text = stt.transcribe(&pcm, &Cancel::new())?;
    let seconds = pcm.len() as f32 / INPUT_RATE as f32;
    println!("{text}");
    println!(
        "({seconds:.1} s of audio in {:.2} s)",
        started.elapsed().as_secs_f32()
    );
    Ok(())
}
