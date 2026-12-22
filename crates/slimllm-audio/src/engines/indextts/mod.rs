//! IndexTTS-2, our candle port (the design notes section 10).

pub mod text;

mod audio_in;
mod bigvgan;
mod cache;
mod campplus;
mod campplus_layers;
mod conditioning;
pub(crate) mod engine;
mod fbank;
mod gpt;
mod mel22k;
mod s2mel;
mod semantic_codec;
mod w2v_bert;
mod w2v_bert_layers;
mod weights;

#[cfg(test)]
mod parity_tests;
#[cfg(test)]
mod real_conditioning_tests;
#[cfg(test)]
mod real_parity_tests;

use std::path::{Path, PathBuf};

use crate::error::AudioError;
use crate::traits::Cancel;

/// Model and golden paths for IndexTTS tensors, including `[1, T, 1024]` speech features.
/// The model folder holds the files of the model list entry (`audio_models.toml`); converted
/// pickles sit at `<converted>/<same relative path>.safetensors`.
pub(crate) struct Paths {
    model_dir: PathBuf,
    converted_dir: PathBuf,
    #[cfg(test)]
    golden_dir: PathBuf,
}

impl Paths {
    /// Paths for the model folder and the folder of its converted copies.
    pub(crate) fn new(model_dir: impl Into<PathBuf>, converted_dir: impl Into<PathBuf>) -> Self {
        Self {
            model_dir: model_dir.into(),
            converted_dir: converted_dir.into(),
            #[cfg(test)]
            golden_dir: env_path(
                "SLIMLLM_INDEXTTS_GOLDEN",
                r"C:\SlimLLM-test\indextts-spike\golden",
            ),
        }
    }

    /// Test paths: environment overrides or the documented local defaults.
    #[cfg(test)]
    pub(crate) fn from_env() -> Self {
        Self::new(
            env_path("SLIMLLM_INDEXTTS_DIR", r"C:\Models\Audio\IndexTTS-2"),
            env_path(
                "SLIMLLM_INDEXTTS_CONVERTED",
                r"C:\Models\Audio\converted\IndexTTS-2",
            ),
        )
    }

    /// Path to the BPE text tokenizer.
    pub(crate) fn bpe_model(&self) -> PathBuf {
        self.model_dir.join("bpe.model")
    }

    /// Path to the w2v-BERT checkpoint whose hidden features have shape `[1, T, 1024]`.
    pub(crate) fn w2v_weights(&self) -> PathBuf {
        self.model_dir.join("w2v-bert-2.0/model.safetensors")
    }

    /// Path to the converted normalization statistics for `[1, T, 1024]` features.
    pub(crate) fn feature_stats(&self) -> PathBuf {
        self.converted_dir.join("wav2vec2bert_stats.safetensors")
    }

    /// Path to the RepCodec checkpoint that maps `[1, T, 1024]` to `[1, T, 1024]`.
    pub(crate) fn codec_weights(&self) -> PathBuf {
        self.model_dir.join("semantic_codec/model.safetensors")
    }

    /// Path to the converted CAMPPlus checkpoint that maps `[1, T, 80]` to `[1, 192]`.
    pub(crate) fn campplus_weights(&self) -> PathBuf {
        self.converted_dir.join("campplus_cn_common.safetensors")
    }

    /// Path to the converted BigVGAN generator.
    pub(crate) fn bigvgan_weights(&self) -> PathBuf {
        self.converted_dir
            .join("bigvgan/bigvgan_generator.safetensors")
    }

    /// Path to S2Mel weights containing the regulator `[1, T, 1024]` to `[1, M, 512]`.
    pub(crate) fn s2mel_weights(&self) -> PathBuf {
        self.converted_dir.join("s2mel.safetensors")
    }

    /// Path to the converted UnifiedVoice checkpoint containing speaker latents `[1, 32, 1280]`.
    pub(crate) fn gpt_weights(&self) -> PathBuf {
        self.converted_dir.join("gpt.safetensors")
    }

    /// Path to a real-clip golden file containing reference tensors such as `[1, T, 1024]`.
    #[cfg(test)]
    pub(crate) fn golden_clip(&self, name: &str) -> PathBuf {
        self.golden_dir.join(format!("clip_{name}.safetensors"))
    }

    /// Path to a GPT golden containing latents `[1, 32, 1280]`, codes `[1, N]` and `[1, N, 1280]`.
    #[cfg(test)]
    pub(crate) fn golden_gpt(&self, name: &str) -> PathBuf {
        self.golden_dir.join(format!("gpt_{name}.safetensors"))
    }

    /// Path to an S2Mel golden containing GPT latent rows `[1,N,1280]` and generated mel.
    #[cfg(test)]
    pub(crate) fn golden_s2mel(&self, name: &str) -> PathBuf {
        self.golden_dir.join(format!("s2mel_{name}.safetensors"))
    }
}

#[cfg(test)]
fn env_path(name: &str, default: &str) -> PathBuf {
    std::env::var_os(name)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(default))
}

/// Maps a model component failure to the crate's user-facing audio error.
pub(crate) fn engine_error(component: &str, error: impl std::fmt::Display) -> AudioError {
    AudioError::Engine(format!("IndexTTS {component}: {error}"))
}

/// Ends a long model loop early; the engine reports it as [`AudioError::Cancelled`].
pub(crate) fn stop_if_cancelled(cancel: &Cancel) -> candle_core::Result<()> {
    if cancel.is_cancelled() {
        candle_core::bail!("cancelled");
    }
    Ok(())
}

/// Returns the named `.safetensors` path after checking that it is a regular file.
pub(crate) fn require_file(path: &Path) -> Result<(), AudioError> {
    if path.is_file() {
        Ok(())
    } else {
        Err(AudioError::Engine(format!(
            "IndexTTS checkpoint not found: {}",
            path.display()
        )))
    }
}
