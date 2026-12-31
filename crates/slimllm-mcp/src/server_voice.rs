//! Voice MCP tools (task 10.5, Rule 17): speak text, transcribe a WAV file, list the voices and
//! the sound devices, and prepare voices from the user's clips. They use the same CPU engines
//! as the desktop app's Voice section and `slimllm voice`, through
//! [`slimllm_voice::EngineFactory`], so tests run them with fakes. Each call loads what it needs
//! and drops it afterwards; nothing stays in memory between calls.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::schemars::{self, JsonSchema};
use rmcp::{tool, tool_router};
use serde::Deserialize;
use serde_json::json;
use slimllm_core::voice_config::VoiceConfig;
use slimllm_voice::prepare::{self, Outcome};
use slimllm_voice::traits::{Cancel, EngineFactory, INPUT_RATE};

use crate::server::SlimServer;
use crate::server_voice_work::{MAX_RECORD_SECONDS, absolute, outcome_json, record, say};

#[path = "server_voice_params.rs"]
mod params;
pub use params::{
    VoicePrepareParams, VoiceRecordParams, VoiceSayParams, VoiceTranscribeParams,
    real_voice_options,
};

/// Builds the cloning encoder for `voice_prepare` from the models folder.
pub use slimllm_voice::prepare::EncoderFactory;

/// What the Voice tools need. Production uses [`real_voice_options`]; tests pass fakes.
#[derive(Clone)]
pub struct VoiceToolOptions {
    pub factory: Arc<dyn EngineFactory>,
    pub encoder: EncoderFactory,
    /// Recorded in prepared voices' metadata.
    pub cloning_revision: String,
}

fn error(message: impl std::fmt::Display) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(message.to_string())])
}

fn success(message: impl Into<String>, value: serde_json::Value) -> CallToolResult {
    let mut result = CallToolResult::success(vec![ContentBlock::text(message)]);
    result.structured_content = Some(value);
    result
}

impl SlimServer {
    fn voice_parts(&self) -> Option<(VoiceToolOptions, VoiceConfig, PathBuf, PathBuf)> {
        let options = self.voice.clone()?;
        let config = self.ctx.config.voice.clone();
        let data = self.ctx.paths.data_dir();
        let models = config.resolve_models_dir(self.ctx.paths.install_dir());
        let voices = config.resolve_voices_dir(data);
        Some((options, config, models, voices))
    }

    /// Prepared and stock voices; `None` when this build or server has no Voice.
    pub(crate) fn voice_names(&self) -> Option<Vec<String>> {
        let (_, _, models, voices) = self.voice_parts()?;
        let places = slimllm_core::models::places::Places::load(self.ctx.paths.data_dir());
        let mut names = prepare::list_prepared(&voices);
        names.extend(prepare::list_prepared(
            &slimllm_voice::manifest::model_folder("pocket-tts", &models, &places)
                .join("embeddings"),
        ));
        Some(names)
    }

    /// Checks an optional `.wav` output path: a full path ending in `.wav`, never one of
    /// SlimLLM's secret files, and an existing file only with `overwrite` (14.3).
    fn wav_output(
        &self,
        output: Option<&str>,
        overwrite: Option<bool>,
    ) -> Result<Option<PathBuf>, String> {
        let Some(output) = output else {
            return Ok(None);
        };
        let path = absolute(output, "output")?;
        let wav = path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("wav"));
        if !wav {
            return Err(format!("output must be a .wav file: {}", path.display()));
        }
        self.ctx.refuse_secret(&path)?;
        if path.exists() && !overwrite.unwrap_or(false) {
            return Err(format!(
                "{} exists; ask the user, then call again with overwrite=true.",
                path.display()
            ));
        }
        Ok(Some(path))
    }
}

/// Runs blocking engine work off the async runtime.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|join| format!("the voice task failed: {join}"))?
}

#[tool_router(router = voice_router, vis = "pub(crate)")]
impl SlimServer {
    #[tool(
        description = "List the voices Voice can speak with: the stock voices and the ones prepared from the user's clips, plus the configured default.",
        annotations(title = "List voices", read_only_hint = true, open_world_hint = false)
    )]
    async fn voice_list(&self) -> CallToolResult {
        let Some((_, config, models, voices)) = self.voice_parts() else {
            return error("Voice MCP support is unavailable in this build.");
        };
        let places = slimllm_core::models::places::Places::load(self.ctx.paths.data_dir());
        let stock = prepare::list_prepared(
            &slimllm_voice::manifest::model_folder("pocket-tts", &models, &places)
                .join("embeddings"),
        );
        let prepared = prepare::list_prepared(&voices);
        success(
            format!(
                "{} stock and {} prepared voices.",
                stock.len(),
                prepared.len()
            ),
            json!({
                "default_voice": config.voice,
                "stock": stock,
                "prepared": prepared,
                "voices_dir": voices.display().to_string(),
                "clips_dir": config.clips_dir.as_ref().map(|p| p.display().to_string()),
            }),
        )
    }

    #[tool(
        description = "List this computer's microphones and speakers, and which ones the Voice config picks (empty means the system default).",
        annotations(
            title = "List sound devices",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn voice_devices(&self) -> CallToolResult {
        let Some((_, config, _, _)) = self.voice_parts() else {
            return error("Voice MCP support is unavailable in this build.");
        };
        let found = blocking(|| {
            Ok((
                slimllm_voice::sound::input_device_names(),
                slimllm_voice::sound::output_device_names(),
            ))
        })
        .await;
        match found {
            Ok((inputs, outputs)) => success(
                format!("{} microphones, {} speakers.", inputs.len(), outputs.len()),
                json!({
                    "microphones": inputs,
                    "speakers": outputs,
                    "configured_microphone": config.input_device,
                    "configured_speakers": config.output_device,
                }),
            ),
            Err(message) => error(message),
        }
    }

    #[tool(
        description = "Speak text with a Voice voice on the CPU. Without `output` it plays on this computer's speakers (ask the user first); with `output` (a full .wav path) it writes a file instead. An existing file is only replaced with overwrite=true after the user agreed.",
        annotations(
            title = "Speak text",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn voice_say(&self, Parameters(params): Parameters<VoiceSayParams>) -> CallToolResult {
        let Some((options, config, _, _)) = self.voice_parts() else {
            return error("Voice MCP support is unavailable in this build.");
        };
        let text = params.text.trim().to_owned();
        if text.is_empty() {
            return error("Give some text to say.");
        }
        if text.chars().count() > config.max_speak_chars {
            return error(format!(
                "The text is longer than {} characters ([voice] max_speak_chars).",
                config.max_speak_chars
            ));
        }
        let output = match self.wav_output(params.output.as_deref(), params.overwrite) {
            Ok(output) => output,
            Err(message) => return error(message),
        };
        let voice = params.voice.unwrap_or_else(|| config.voice.clone());
        let result =
            blocking(move || say(&options, &config, &text, &voice, output.as_deref())).await;
        match result {
            Ok(done) => success(done.message.clone(), done.json()),
            Err(message) => error(message),
        }
    }

    #[tool(
        description = "Turn a .wav file into text with Voice's listening model (on the CPU). Give the full path.",
        annotations(
            title = "Transcribe a WAV file",
            read_only_hint = true,
            open_world_hint = false
        )
    )]
    async fn voice_transcribe(
        &self,
        Parameters(params): Parameters<VoiceTranscribeParams>,
    ) -> CallToolResult {
        let Some((options, config, _, _)) = self.voice_parts() else {
            return error("Voice MCP support is unavailable in this build.");
        };
        let path = match absolute(&params.path, "path")
            .and_then(|path| self.ctx.refuse_secret(&path).map(|()| path))
        {
            Ok(path) => path,
            Err(message) => return error(message),
        };
        let result = blocking(move || {
            use slimllm_voice::sound::{resample::resample_mono, wav::read_wav};
            let (pcm, rate) = read_wav(&path).map_err(|e| format!("cannot read the file: {e}"))?;
            let pcm = resample_mono(&pcm, rate, INPUT_RATE).map_err(|e| e.to_string())?;
            let mut stt = options
                .factory
                .stt(&config)
                .map_err(|e| format!("cannot load the listening model: {e}"))?;
            let text = stt
                .transcribe(&pcm, &Cancel::new())
                .map_err(|e| e.to_string())?;
            Ok((text, pcm.len() as f32 / INPUT_RATE as f32))
        })
        .await;
        match result {
            Ok((text, seconds)) => success(
                text.clone(),
                json!({"text": text, "audio_seconds": seconds}),
            ),
            Err(message) => error(message),
        }
    }

    #[tool(
        description = "Record from this computer's microphone for a number of seconds (1-120), optionally keep it as a .wav file and/or turn it into text. The microphone is private: ask the user before every recording.",
        annotations(
            title = "Record from the microphone",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn voice_record(
        &self,
        Parameters(params): Parameters<VoiceRecordParams>,
    ) -> CallToolResult {
        let Some((options, config, _, _)) = self.voice_parts() else {
            return error("Voice MCP support is unavailable in this build.");
        };
        if !(1..=MAX_RECORD_SECONDS).contains(&params.seconds) {
            return error(format!("seconds must be 1 to {MAX_RECORD_SECONDS}."));
        }
        let output = match self.wav_output(params.output.as_deref(), params.overwrite) {
            Ok(output) => output,
            Err(message) => return error(message),
        };
        let transcribe = params.transcribe.unwrap_or(false);
        let seconds = params.seconds;
        let result = blocking(move || {
            let pcm = record(&options, &config, seconds)?;
            if let Some(path) = &output {
                slimllm_voice::sound::wav::write_wav(path, INPUT_RATE, &pcm)
                    .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
            }
            let text = if transcribe {
                let mut stt = options
                    .factory
                    .stt(&config)
                    .map_err(|e| format!("cannot load the listening model: {e}"))?;
                Some(
                    stt.transcribe(&pcm, &Cancel::new())
                        .map_err(|e| e.to_string())?,
                )
            } else {
                None
            };
            Ok((pcm.len() as f32 / INPUT_RATE as f32, output, text))
        })
        .await;
        match result {
            Ok((heard, output, text)) => success(
                format!("Recorded {heard:.1} s."),
                json!({
                    "audio_seconds": heard,
                    "output": output.map(|p| p.display().to_string()),
                    "text": text,
                }),
            ),
            Err(message) => error(message),
        }
    }

    #[tool(
        description = "Prepare voices from the user's .wav clips (at least 3 seconds each) so Voice can speak with them. Give full paths of clips or folders. The clips are never changed; skipped files come back with a reason, and if no clip could be prepared the call fails with the reasons. force=true replaces existing voices: only after the user agreed. remember=true with one folder also saves it as the user's voice samples folder.",
        annotations(
            title = "Prepare voices",
            read_only_hint = false,
            destructive_hint = true,
            open_world_hint = false
        )
    )]
    async fn voice_prepare(
        &self,
        Parameters(params): Parameters<VoicePrepareParams>,
    ) -> CallToolResult {
        let Some((options, _, models, voices)) = self.voice_parts() else {
            return error("Voice MCP support is unavailable in this build.");
        };
        if params.paths.is_empty() {
            return error("Give at least one .wav file or folder.");
        }
        let mut sources = Vec::with_capacity(params.paths.len());
        for path in &params.paths {
            match absolute(path, "Every path") {
                Ok(path) => sources.push(path),
                Err(message) => return error(message),
            }
        }
        if params.remember.unwrap_or(false) {
            let [folder] = sources.as_slice() else {
                return error("remember=true needs exactly one folder in paths.");
            };
            if !folder.is_dir() {
                return error("remember=true needs a folder, not a file.");
            }
            let Some(path) =
                slimllm_core::config::config_file_path(self.ctx.config_path.as_deref())
            else {
                return error("There is no configuration file to save the folder in.");
            };
            if let Err(e) = slimllm_core::voice_config::remember_clips_dir(&path, folder) {
                return error(e);
            }
        }
        let prepare_options = prepare::Options {
            name: params.name,
            force: params.force.unwrap_or(false),
            model_revision: options.cloning_revision.clone(),
        };
        let result = blocking(move || {
            let mut encoder = (options.encoder)(&models)
                .map_err(|e| format!("cannot load the cloning model: {e}"))?;
            prepare::prepare(&sources, &voices, encoder.as_mut(), &prepare_options)
                .map_err(|e| e.to_string())
        })
        .await;
        match result {
            Ok(outcomes) => {
                let rows: Vec<_> = outcomes.iter().map(outcome_json).collect();
                let made = outcomes
                    .iter()
                    .filter(|o| matches!(o, Outcome::Prepared { .. }))
                    .count();
                // Nothing prepared is a failure, so a caller does not take it for success
                // (found by 14.2 part d); the skip reasons say what to fix.
                if made == 0 {
                    let reasons: Vec<String> = rows
                        .iter()
                        .map(|row| {
                            format!(
                                "{}: {}",
                                row["source"].as_str().unwrap_or("?"),
                                row["reason"].as_str().unwrap_or("not prepared")
                            )
                        })
                        .collect();
                    return error(format!("No clip was prepared. {}", reasons.join("; ")));
                }
                success(
                    format!("{made} of {} clips prepared.", outcomes.len()),
                    json!({"outcomes": rows}),
                )
            }
            Err(message) => error(message),
        }
    }
}
