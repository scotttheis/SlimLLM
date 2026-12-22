//! The listening engine: Moonshine base (English) run through pure-Rust `tract` (task 8.26,
//! the design notes). Ported from the 8.18 spike: one encoder pass over the whole utterance,
//! then greedy decoding with cached attention (`decoder_with_past`). No audio is padded to a
//! fixed length, so short turns are fast. The cancel flag is checked before every token.

use std::path::Path;
use std::sync::Arc;

use tokenizers::Tokenizer;
use tract_onnx::prelude::*;

use crate::error::{Result, VoiceError};
use crate::manifest::{Manifest, default_dir, ensure_loadable, verify_file};
use crate::traits::{Cancel, INPUT_RATE, Stt};

const MODEL_ID: &str = "moonshine-base-en";
const START_TOKEN: i64 = 1;
const END_TOKEN: i64 = 2;
/// Decoder layers; each carries four cache tensors (decoder key/value, encoder key/value).
const LAYERS: usize = 8;
/// Longest utterance accepted (the VAD already cuts at `max_utterance_secs`).
const MAX_SECONDS: usize = 60;

type Plan = Arc<TypedRunnableModel>;

fn model_error(error: impl std::fmt::Display) -> VoiceError {
    VoiceError::Model(format!("Moonshine: {error:#}"))
}

fn load_plan(path: &Path) -> Result<Plan> {
    ensure_loadable(&path.to_string_lossy())?;
    tract_onnx::onnx()
        .model_for_path(path)
        .and_then(tract_onnx::prelude::InferenceModelExt::into_optimized)
        .and_then(tract_onnx::prelude::IntoRunnable::into_runnable)
        .map_err(model_error)
}

pub struct MoonshineStt {
    encoder: Plan,
    decoder: Plan,
    decoder_past: Plan,
    tokenizer: Tokenizer,
}

impl MoonshineStt {
    /// Loads the four model files from `<models_dir>/moonshine-base-en` after checking every
    /// pinned hash.
    pub fn load(models_dir: &Path) -> Result<Self> {
        Self::load_from(&default_dir(MODEL_ID, models_dir)?)
    }

    /// Like [`Self::load`], from the model's own folder.
    pub fn load_from(dir: &Path) -> Result<Self> {
        let manifest = Manifest::built_in()?;
        let spec = manifest
            .model(MODEL_ID)
            .ok_or_else(|| VoiceError::Manifest(format!("{MODEL_ID} is not listed")))?;
        for file in &spec.files {
            verify_file(&dir.join(&file.path), file)?;
        }
        let tokenizer = Tokenizer::from_file(dir.join("tokenizer.json")).map_err(model_error)?;
        Ok(Self {
            encoder: load_plan(&dir.join("encoder_model.onnx"))?,
            decoder: load_plan(&dir.join("decoder_model.onnx"))?,
            decoder_past: load_plan(&dir.join("decoder_with_past_model.onnx"))?,
            tokenizer,
        })
    }

    fn run(&self, pcm: &[f32], cancel: &Cancel) -> TractResult<String> {
        let input = tract_ndarray::Array2::from_shape_vec((1, pcm.len()), pcm.to_vec())?;
        let hidden = self
            .encoder
            .spawn()?
            .run(tvec!(input.into_tensor().into()))?
            .remove(0);
        // About 6.5 tokens a second is a generous ceiling; it stops a runaway repeat.
        let max_tokens = ((pcm.len() as f32 / INPUT_RATE as f32) * 6.5).ceil() as usize + 4;
        let first = tract_ndarray::Array2::from_shape_vec((1, 1), vec![START_TOKEN])?;
        let mut out = self
            .decoder
            .spawn()?
            .run(tvec!(first.into_tensor().into(), hidden))?;
        let mut next = argmax(&out[0])?;
        let mut cache: Vec<TValue> = out.drain(1..).collect();
        let mut past = self.decoder_past.spawn()?;
        let mut ids: Vec<u32> = Vec::new();
        for _ in 0..max_tokens {
            if next == END_TOKEN || cancel.is_set() {
                break;
            }
            ids.push(next as u32);
            let token = tract_ndarray::Array2::from_shape_vec((1, 1), vec![next])?;
            let mut inputs: TVec<TValue> = tvec!(token.into_tensor().into());
            inputs.extend(cache.iter().cloned());
            let mut result = past.run(inputs)?;
            next = argmax(&result[0])?;
            let updated: Vec<TValue> = result.drain(1..).collect();
            for layer in 0..LAYERS {
                cache[layer * 4] = updated[layer * 2].clone();
                cache[layer * 4 + 1] = updated[layer * 2 + 1].clone();
            }
        }
        if cancel.is_set() {
            return Ok(String::new());
        }
        self.tokenizer
            .decode(&ids, true)
            .map_err(|error| anyhow_error(&error.to_string()))
    }
}

fn anyhow_error(message: &str) -> TractError {
    TractError::msg(message.to_string())
}

fn argmax(logits: &TValue) -> TractResult<i64> {
    let view = logits.to_plain_array_view::<f32>()?;
    let last = view.shape()[1] - 1;
    let row = view.index_axis(tract_ndarray::Axis(1), last);
    let best = row.iter().enumerate().fold(
        (0, f32::MIN),
        |best, (i, &v)| if v > best.1 { (i, v) } else { best },
    );
    Ok(best.0 as i64)
}

impl Stt for MoonshineStt {
    fn transcribe(&mut self, pcm_16k: &[f32], cancel: &Cancel) -> Result<String> {
        if pcm_16k.is_empty() || cancel.is_set() {
            return Ok(String::new());
        }
        if pcm_16k.len() > MAX_SECONDS * INPUT_RATE as usize {
            return Err(VoiceError::Input(format!(
                "an utterance may be at most {MAX_SECONDS} seconds"
            )));
        }
        if pcm_16k.iter().any(|s| !s.is_finite()) {
            return Err(VoiceError::Input("samples must be finite numbers".into()));
        }
        Ok(self
            .run(pcm_16k, cancel)
            .map_err(model_error)?
            .trim()
            .to_string())
    }
}

/// An utterance is only used when it has at least two words (the design notes §3).
#[must_use]
pub fn enough_words(text: &str) -> bool {
    text.split_whitespace().count() >= 2
}
