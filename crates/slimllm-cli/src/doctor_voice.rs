//! Voice checks for `slimllm doctor` (task 8.30): the model files and their hashes, at least one
//! voice, the audio devices, and a hint about the Windows microphone privacy switch.

use std::path::Path;

use slimllm_core::models::places::Places;
use slimllm_core::voice_config::VoiceConfig;
use slimllm_voice::manifest::{Manifest, model_folder};
use slimllm_voice::prepare::list_prepared;

use crate::Ctx;

use super::{Level, Report};

/// Models Voice cannot run without. `pocket-tts-cloning` is only for `voice prepare`.
const REQUIRED: [(&str, &str); 3] = [
    ("pocket-tts", "speaking"),
    ("moonshine-base-en", "listening"),
    ("silero-vad", "hearing when you talk"),
];

pub(crate) struct VoiceLine {
    pub level: Level,
    pub what: String,
    pub detail: String,
    pub fix: String,
}

impl VoiceLine {
    fn new(level: Level, what: &str, detail: impl Into<String>, fix: &str) -> Self {
        Self {
            level,
            what: what.to_string(),
            detail: detail.into(),
            fix: fix.to_string(),
        }
    }
}

pub(super) fn check(ctx: &Ctx, report: &mut Report) {
    if !ctx.config.voice.enabled {
        report.line(Level::Ok, "voice", "off ([voice] enabled = false)", "");
        return;
    }
    let manifest = Manifest::built_in().map_err(|error| error.to_string());
    let inputs = slimllm_voice::sound::input_device_names();
    let outputs = slimllm_voice::sound::output_device_names();
    for line in voice_lines_in(
        &ctx.config.voice,
        ctx.paths.install_dir(),
        ctx.paths.data_dir(),
        &manifest,
        &inputs,
        &outputs,
    ) {
        report.line(line.level, &line.what, &line.detail, &line.fix);
    }
}

#[cfg(test)]
pub(crate) fn voice_lines(
    config: &VoiceConfig,
    data_dir: &Path,
    manifest: &Result<Manifest, String>,
    inputs: &[String],
    outputs: &[String],
) -> Vec<VoiceLine> {
    voice_lines_in(config, data_dir, data_dir, manifest, inputs, outputs)
}

fn voice_lines_in(
    config: &VoiceConfig,
    install_dir: &Path,
    data_dir: &Path,
    manifest: &Result<Manifest, String>,
    inputs: &[String],
    outputs: &[String],
) -> Vec<VoiceLine> {
    let models_dir = config.resolve_models_dir(install_dir);
    let voices_dir = config.resolve_voices_dir(data_dir);
    let places = Places::load(data_dir);
    let mut lines = Vec::new();
    if models_dir.is_dir() {
        lines.push(VoiceLine::new(
            Level::Ok,
            "voice models folder",
            format!("{} exists", models_dir.display()),
            "",
        ));
    } else {
        lines.push(VoiceLine::new(
            Level::Fail,
            "voice models folder",
            format!("{} does not exist", models_dir.display()),
            "set [voice] models_dir, then run scripts/fetch-voice-models.sh",
        ));
    }
    match manifest {
        Ok(manifest) => lines.extend(model_lines_placed(manifest, &models_dir, &places)),
        Err(error) => lines.push(VoiceLine::new(
            Level::Fail,
            "voice models",
            format!("cannot read the built-in model list: {error}"),
            "repair crates/slimllm-voice/voice_models.toml and rebuild",
        )),
    }
    lines.extend(voice_file_lines_placed(
        config,
        &models_dir,
        &places,
        &voices_dir,
    ));
    lines.extend(device_lines(inputs, outputs, config));
    lines
}

#[cfg(test)]
fn model_lines(manifest: &Manifest, models_dir: &Path) -> Vec<VoiceLine> {
    model_lines_placed(manifest, models_dir, &Places::default())
}

fn model_lines_placed(manifest: &Manifest, models_dir: &Path, places: &Places) -> Vec<VoiceLine> {
    let mut lines = Vec::new();
    for (id, purpose) in REQUIRED {
        let what = format!("voice model '{id}' ({purpose})");
        let Some(spec) = manifest.model(id) else {
            lines.push(VoiceLine::new(
                Level::Fail,
                &what,
                "not in the built-in model list",
                "rebuild with the current voice_models.toml",
            ));
            continue;
        };
        match spec.verify_in(&spec.model_dir(models_dir, places)) {
            Ok(()) => lines.push(VoiceLine::new(
                Level::Ok,
                &what,
                format!(
                    "{} files present and matching their hashes",
                    spec.files.len()
                ),
                "",
            )),
            Err(error) => lines.push(VoiceLine::new(
                Level::Fail,
                &what,
                error.to_string(),
                "run scripts/fetch-voice-models.sh",
            )),
        }
    }
    lines
}

#[cfg(test)]
fn voice_file_lines(config: &VoiceConfig, models_dir: &Path, voices_dir: &Path) -> Vec<VoiceLine> {
    voice_file_lines_placed(config, models_dir, &Places::default(), voices_dir)
}

fn voice_file_lines_placed(
    config: &VoiceConfig,
    models_dir: &Path,
    places: &Places,
    voices_dir: &Path,
) -> Vec<VoiceLine> {
    let mine = list_prepared(voices_dir);
    let stock = list_prepared(&model_folder("pocket-tts", models_dir, places).join("embeddings"));
    let mut lines = Vec::new();
    if mine.is_empty() && stock.is_empty() {
        lines.push(VoiceLine::new(
            Level::Fail,
            "voices",
            "no voice files found",
            "run scripts/fetch-voice-models.sh, or `slimllm voice prepare <folder of .wav clips>`",
        ));
    } else {
        lines.push(VoiceLine::new(
            Level::Ok,
            "voices",
            format!("{} of yours, {} stock", mine.len(), stock.len()),
            "",
        ));
        let chosen = &config.voice;
        if !mine.contains(chosen) && !stock.contains(chosen) {
            lines.push(VoiceLine::new(
                Level::Warn,
                "configured voice",
                format!("'{chosen}' is not among the voices"),
                "pick another in the GUI, or set [voice] voice (see `slimllm voice list`)",
            ));
        }
    }
    lines
}

fn device_lines(inputs: &[String], outputs: &[String], config: &VoiceConfig) -> Vec<VoiceLine> {
    let mut lines = Vec::new();
    if config.input_file().is_some() {
        lines.push(VoiceLine::new(
            Level::Ok,
            "microphone",
            format!("a WAV file stands in for it ({})", config.input_device),
            "",
        ));
    } else if inputs.is_empty() {
        lines.push(VoiceLine::new(
            Level::Warn,
            "microphone",
            "no input device found",
            "plug in a microphone; on Windows also check Settings > Privacy & security > Microphone (allow desktop apps)",
        ));
    } else {
        lines.push(VoiceLine::new(
            Level::Ok,
            "microphone",
            format!("{} device(s); first: {}", inputs.len(), inputs[0]),
            "",
        ));
    }
    if outputs.is_empty() {
        lines.push(VoiceLine::new(
            Level::Warn,
            "speakers",
            "no output device found",
            "connect speakers or headphones",
        ));
    } else {
        lines.push(VoiceLine::new(
            Level::Ok,
            "speakers",
            format!("{} device(s); first: {}", outputs.len(), outputs[0]),
            "",
        ));
    }
    lines
}

#[cfg(test)]
#[path = "doctor_voice_tests.rs"]
mod tests;
