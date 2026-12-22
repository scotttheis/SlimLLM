//! Voice activity detection with Silero VAD run through pure-Rust `tract` (task 8.25).
//! The 16 kHz export (`silero_vad_openvino_16k.onnx`) takes 64 samples of context plus a 512
//! sample frame and a `[2, 1, 128]` state, and returns a speech probability and the next state
//! (spike numbers in docs/ENVIRONMENT.md "Voice spike": 0.06 ms per frame).

use std::path::Path;

use tract_onnx::prelude::*;

use crate::error::{Result, VoiceError};
use crate::manifest::{Manifest, default_dir, ensure_loadable, verify_file};
use crate::traits::{FRAME_SAMPLES, Vad};

const MODEL_ID: &str = "silero-vad";
const CONTEXT: usize = 64;
const STATE_SHAPE: (usize, usize, usize) = (2, 1, 128);

type Plan = std::sync::Arc<TypedSimplePlan>;

fn model_error(error: impl std::fmt::Display) -> VoiceError {
    VoiceError::Model(format!("Silero VAD: {error:#}"))
}

pub struct SileroVad {
    plan: Plan,
    state: tract_ndarray::Array3<f32>,
    context: Vec<f32>,
}

impl SileroVad {
    /// Loads the model from `<models_dir>/silero-vad` after checking its pinned hash.
    pub fn load(models_dir: &Path) -> Result<Self> {
        Self::load_from(&default_dir(MODEL_ID, models_dir)?)
    }

    /// Like [`Self::load`], from the model's own folder.
    pub fn load_from(dir: &Path) -> Result<Self> {
        let manifest = Manifest::built_in()?;
        let spec = manifest
            .model(MODEL_ID)
            .ok_or_else(|| VoiceError::Manifest(format!("{MODEL_ID} is not listed")))?;
        let file = spec
            .files
            .first()
            .ok_or_else(|| VoiceError::Manifest(format!("{MODEL_ID} lists no files")))?;
        let path = dir.join(&file.path);
        verify_file(&path, file)?;
        ensure_loadable(&path.to_string_lossy())?;
        let plan = tract_onnx::onnx()
            .model_for_path(&path)
            .and_then(|m| m.with_input_fact(0, f32::fact([1, CONTEXT + FRAME_SAMPLES]).into()))
            .and_then(|m| m.with_input_fact(1, f32::fact([2, 1, 128]).into()))
            .and_then(tract_onnx::prelude::InferenceModelExt::into_optimized)
            .and_then(tract_onnx::prelude::IntoRunnable::into_runnable)
            .map_err(model_error)?;
        Ok(Self {
            plan,
            state: tract_ndarray::Array3::zeros(STATE_SHAPE),
            context: vec![0.0; CONTEXT],
        })
    }

    fn run(&mut self, frame: &[f32; FRAME_SAMPLES]) -> TractResult<f32> {
        let mut input = self.context.clone();
        input.extend_from_slice(frame);
        self.context = input[input.len() - CONTEXT..].to_vec();
        let x = tract_ndarray::Array2::from_shape_vec((1, CONTEXT + FRAME_SAMPLES), input)?;
        let out = self.plan.run(tvec!(
            x.into_tensor().into(),
            self.state.clone().into_tensor().into()
        ))?;
        let prob = out[0].to_plain_array_view::<f32>()?[[0, 0]];
        self.state = out[1]
            .to_plain_array_view::<f32>()?
            .to_owned()
            .into_dimensionality()?;
        Ok(prob)
    }
}

impl Vad for SileroVad {
    /// A frame the model cannot score counts as silence (and is logged), never a crash.
    fn speech_prob(&mut self, frame: &[f32; FRAME_SAMPLES]) -> f32 {
        match self.run(frame) {
            Ok(prob) => prob,
            Err(error) => {
                tracing::warn!(%error, "voice activity model failed on a frame");
                0.0
            }
        }
    }

    fn reset(&mut self) {
        self.state = tract_ndarray::Array3::zeros(STATE_SHAPE);
        self.context = vec![0.0; CONTEXT];
    }
}
