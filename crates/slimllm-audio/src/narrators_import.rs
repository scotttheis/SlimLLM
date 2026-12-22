//! Construction of narrators from engine presets, reference clips and converted prompts.

use std::fs;
use std::io;
use std::path::Path;

use crate::error::Result;
use crate::narrators::{Narrator, NarratorStore};
use crate::narrators_io::{import_error, valid_label};
use crate::traits::VoiceRef;

impl NarratorStore {
    /// Add a named preset from the currently loaded engine.
    pub fn add_from_preset(&mut self, name: &str, engine: &str, preset: &str) -> Result<()> {
        let name = valid_label(&self.path, name, "narrator name")?;
        let engine = valid_label(&self.path, engine, "engine id")?;
        let preset = valid_label(&self.path, preset, "preset name")?;
        self.add(Narrator::new(name, engine, VoiceRef::Preset(preset)))
    }

    /// Add a reference clip of at least three seconds and read a neighboring transcript.
    pub fn add_from_clip(&mut self, name: &str, engine: &str, wav: &Path) -> Result<()> {
        self.add_from_clip_mode(name, engine, wav, ClipCloneMode::Auto)
    }

    /// Like [`Self::add_from_clip`], choosing whether the clip's words are used (see
    /// [`ClipCloneMode`]). `Icl` is refused when the clip has no `.reference.txt`.
    pub fn add_from_clip_mode(
        &mut self,
        name: &str,
        engine: &str,
        wav: &Path,
        mode: ClipCloneMode,
    ) -> Result<()> {
        if !has_extension(wav, "wav") || !wav.is_file() {
            return Err(import_error(wav, "choose an existing .wav reference clip"));
        }
        let reader = hound::WavReader::open(wav).map_err(|error| import_error(wav, error))?;
        let spec = reader.spec();
        if spec.sample_rate == 0 || reader.duration() < spec.sample_rate.saturating_mul(3) {
            return Err(import_error(
                wav,
                "reference clips must be at least 3 seconds long",
            ));
        }
        let transcript = clip_transcript_for_mode(wav, mode)?;
        let name = valid_label(&self.path, name, "narrator name")?;
        let engine = valid_label(&self.path, engine, "engine id")?;
        self.add(Narrator::new(
            name,
            engine,
            VoiceRef::Clip {
                wav: wav.to_path_buf(),
                transcript,
            },
        ))
    }

    /// Add a converted prompt file; raw PyTorch prompts are not accepted here.
    pub fn add_from_prompt(&mut self, name: &str, engine: &str, prompt: &Path) -> Result<()> {
        if !has_extension(prompt, "safetensors") || !prompt.is_file() {
            return Err(import_error(
                prompt,
                "choose an existing converted .safetensors voice prompt",
            ));
        }
        let name = valid_label(&self.path, name, "narrator name")?;
        let engine = valid_label(&self.path, engine, "engine id")?;
        self.add(Narrator::new(
            name,
            engine,
            VoiceRef::Prompt(prompt.to_path_buf()),
        ))
    }
}

/// How a clip narrator copies a voice (VOICE_CLONE_PLAN §7.4). The choice is stored as the
/// narrator's transcript: with words the engine also matches the clip's speech (ICL), without
/// it copies the voice alone. Named for the MCP values `auto`, `xvector` and `icl`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClipCloneMode {
    /// Use the clip's `.reference.txt` when it exists and is not empty.
    #[default]
    Auto,
    /// Voice only: ignore any transcript (for a clip whose text does not match its audio).
    XVector,
    /// Voice and words: the clip must have a non-empty `.reference.txt`.
    Icl,
}

impl ClipCloneMode {
    /// Parses the MCP value `auto`, `xvector` or `icl` (case ignored).
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "xvector" => Some(Self::XVector),
            "icl" => Some(Self::Icl),
            _ => None,
        }
    }
}

/// The transcript a clip narrator keeps for `mode`: the trimmed `<clip>.reference.txt` (if
/// any) for `Auto`, nothing for `XVector`, and for `Icl` the text or an error.
pub fn clip_transcript_for_mode(wav: &Path, mode: ClipCloneMode) -> Result<Option<String>> {
    if mode == ClipCloneMode::XVector {
        return Ok(None);
    }
    let transcript_path = wav.with_extension("reference.txt");
    let transcript = match fs::read_to_string(&transcript_path) {
        Ok(text) if !text.trim().is_empty() => Some(text.trim().to_owned()),
        Ok(_) => None,
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(import_error(&transcript_path, error)),
    };
    if mode == ClipCloneMode::Icl && transcript.is_none() {
        return Err(import_error(
            &transcript_path,
            "clone_mode icl needs a non-empty .reference.txt beside the clip; use auto or \
             xvector",
        ));
    }
    Ok(transcript)
}

fn has_extension(path: &Path, extension: &str) -> bool {
    path.extension()
        .is_some_and(|current| current.to_string_lossy().eq_ignore_ascii_case(extension))
}

#[cfg(test)]
#[path = "narrators_import_tests.rs"]
mod tests;
