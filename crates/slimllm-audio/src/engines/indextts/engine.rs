//! IndexTTS-2 speaking engine for reference WAV clips.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use candle_core::{DType, Device as CandleDevice, Tensor};
use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};

use super::bigvgan::BigVgan;
use super::cache::{CachedClip, cache_key, read_cached, weights_stamp, write_cached};
use super::conditioning::{ClipConditioning, ConditioningModels};
use super::gpt::{SamplingOptions, UnifiedVoiceGpt};
use super::s2mel::S2Mel;
use super::semantic_codec::SemanticVq;
use super::text::TextFrontend;
use super::{Paths, engine_error};
use crate::engines::adapter::DeviceCleanup;
use crate::error::AudioError;
use crate::traits::{Cancel, Device, EngineInfo, SpeakRequest, SpeechEngine, VoiceRef};

const SAMPLE_RATE: u32 = 22_050;
const EOS_TOKEN: u32 = 8193;
const CODEBOOK_SIZE: u32 = 8192;
const MEL_CHANNELS: usize = 80;
const MEL_FRAMES_PER_CODE: f32 = 1.72;
const INTER_SEGMENT_SILENCE_MS: usize = 200;
const FINAL_FADE_MS: usize = 20;

/// IndexTTS-2 F32 inference components.
pub(crate) struct IndexTts2Engine {
    info: EngineInfo,
    paths: Paths,
    device: CandleDevice,
    text: TextFrontend,
    gpt: UnifiedVoiceGpt,
    s2mel: S2Mel,
    semantic_vq: SemanticVq,
    bigvgan: BigVgan,
    /// Sizes and times of the converted files; part of every cache key.
    weights_stamp: String,
    cache_dir: Option<PathBuf>,
    memory: HashMap<String, CachedClip>,
    // Last field: synchronize after model tensors queue their CUDA frees.
    _cleanup: Option<DeviceCleanup>,
}

impl IndexTts2Engine {
    /// Loads persistent generation models for CPU or CUDA device zero.
    pub(crate) fn load(
        dir: &Path,
        converted: &Path,
        device: Device,
        cache_dir: Option<PathBuf>,
    ) -> Result<Self, AudioError> {
        let (device, cleanup) = match device {
            Device::Cpu => (CandleDevice::Cpu, None),
            Device::Gpu => {
                let selection = crate::engines::to_selection(device);
                let device = selection
                    .resolve()
                    .map_err(|error| engine_error(&selection.label(), error))?;
                (device.clone(), Some(DeviceCleanup(device)))
            }
        };
        let paths = Paths::new(dir, converted);
        let text = TextFrontend::from_model_file(paths.bpe_model())?;
        let gpt = UnifiedVoiceGpt::load(&paths, &device)?;
        let s2mel = S2Mel::load(&paths, &device)?;
        let semantic_vq = SemanticVq::load(&paths, &device)?;
        let bigvgan = BigVgan::load(&paths, &device)?;
        let weights_stamp = weights_stamp(&[
            paths.w2v_weights(),
            paths.feature_stats(),
            paths.codec_weights(),
            paths.campplus_weights(),
            paths.s2mel_weights(),
            paths.gpt_weights(),
        ]);
        let info = EngineInfo {
            id: "indextts2".into(),
            name: "IndexTTS-2".into(),
            sample_rate: SAMPLE_RATE,
            can_clone: true,
            has_presets: false,
            takes_style: false,
            native_speed: false,
            streams: true,
        };
        Ok(Self {
            info,
            paths,
            device,
            text,
            gpt,
            s2mel,
            semantic_vq,
            bigvgan,
            weights_stamp,
            cache_dir,
            memory: HashMap::new(),
            _cleanup: cleanup,
        })
    }

    /// The clip's conditioning: from memory, then the disk cache, else computed (and kept).
    /// On a hit `ConditioningModels` is never loaded.
    fn clip_conditioning(&mut self, wav: &Path) -> Result<CachedClip, AudioError> {
        let key = cache_key(&self.weights_stamp, &std::fs::read(wav)?);
        if let Some(found) = self.memory.get(&key) {
            return Ok(found.clone());
        }
        let on_disk = self
            .cache_dir
            .as_deref()
            .and_then(|dir| read_cached(dir, &key, &self.device));
        let clip = if let Some(found) = on_disk {
            found
        } else {
            let models = ConditioningModels::load(&self.paths, &self.device)?;
            let fresh = ClipConditioning::compute_wav(wav, &models)?;
            drop(models);
            let (speaker_latents, emovec) = self.gpt.condition(&fresh.spk_cond_emb)?;
            let clip = CachedClip {
                speaker_latents,
                emovec,
                style: fresh.style,
                ref_mel: fresh.ref_mel,
                prompt_condition: fresh.prompt_condition,
            };
            if let Some(dir) = &self.cache_dir {
                write_cached(dir, &key, &clip);
            }
            clip
        };
        self.memory.insert(key, clip.clone());
        Ok(clip)
    }

    fn speak_clip(
        &mut self,
        text: &str,
        wav: &Path,
        seed: Option<u64>,
        cancel: &Cancel,
        sink: &mut dyn FnMut(&[f32]),
    ) -> Result<(), AudioError> {
        if cancel.is_cancelled() {
            return Err(AudioError::Cancelled);
        }
        let encoded = self.text.encode(text)?;
        if encoded.segments.is_empty() {
            return Err(AudioError::Engine(
                "IndexTTS-2 needs text containing speakable words".into(),
            ));
        }

        let CachedClip {
            speaker_latents,
            emovec,
            style,
            ref_mel,
            prompt_condition,
        } = self.clip_conditioning(wav)?;
        let base_seed = seed.unwrap_or_else(rand::random);

        for (segment_index, segment) in encoded.segments.iter().enumerate() {
            if cancel.is_cancelled() {
                return Err(AudioError::Cancelled);
            }
            let segment_number = u64::try_from(segment_index)
                .map_err(|error| engine_error("segment index", error))?;
            let sampling = SamplingOptions {
                seed: Some(segment_seed(base_seed, segment_number, 0)),
                ..SamplingOptions::default()
            };
            let generated =
                self.gpt
                    .generate(&speaker_latents, &emovec, &segment.ids, &sampling, cancel)?;
            let codes = codes_without_eos(generated.codes)?;
            let codes_i64 = codes.iter().copied().map(i64::from).collect::<Vec<_>>();
            let code_tensor = Tensor::from_vec(codes_i64, (1, codes.len()), &self.device)
                .map_err(|error| engine_error("generated code tensor", error))?;
            let latent = self
                .gpt
                .latent_pass(&speaker_latents, &emovec, &segment.ids, &codes)?
                .to_dtype(DType::F32)
                .map_err(|error| engine_error("GPT latent F32 conversion", error))?;
            let vq2emb = self.semantic_vq.vq2emb(&code_tensor)?;
            let target_frames = (codes.len() as f32 * MEL_FRAMES_PER_CODE).floor() as usize;
            if target_frames == 0 {
                return Err(AudioError::Engine(
                    "IndexTTS-2 generated no mel frames for this segment".into(),
                ));
            }
            let prompt_frames = prompt_condition
                .dim(1)
                .map_err(|error| engine_error("prompt condition shape", error))?;
            let total_frames = prompt_frames
                .checked_add(target_frames)
                .ok_or_else(|| engine_error("S2Mel noise shape", "frame count overflow"))?;
            let noise_seed = segment_seed(base_seed, segment_number, 1);
            let noise_values = gaussian_noise(MEL_CHANNELS * total_frames, noise_seed);
            let noise =
                Tensor::from_vec(noise_values, (1, MEL_CHANNELS, total_frames), &self.device)
                    .map_err(|error| engine_error("S2Mel noise tensor", error))?;
            let mel = self.s2mel.generate_mel(
                &code_tensor,
                &latent,
                &vq2emb,
                &prompt_condition,
                &ref_mel,
                &style,
                &noise,
                cancel,
            )?;
            let audio = self.bigvgan.forward(&mel)?;
            if cancel.is_cancelled() {
                return Err(AudioError::Cancelled);
            }
            let audio = audio
                .to_device(&CandleDevice::Cpu)
                .and_then(|value| value.flatten_all())
                .and_then(|value| value.to_vec1::<f32>())
                .map_err(|error| engine_error("generated audio transfer", error))?;
            let mut chunk = join_segment(segment_index, audio);
            if segment_index + 1 == encoded.segments.len() {
                fade_tail_linear(&mut chunk, SAMPLE_RATE, FINAL_FADE_MS);
            }
            sink(&chunk);
        }
        Ok(())
    }
}

impl SpeechEngine for IndexTts2Engine {
    fn info(&self) -> &EngineInfo {
        &self.info
    }

    fn presets(&self) -> Vec<String> {
        Vec::new()
    }

    fn synthesize(
        &mut self,
        req: &SpeakRequest,
        cancel: &Cancel,
        sink: &mut dyn FnMut(&[f32]),
    ) -> Result<(), AudioError> {
        let wav = clip_voice_path(req.voice)?;
        match self.speak_clip(req.text, wav, req.seed, cancel, sink) {
            // A loop that stopped early reports a model error; the user pressed Stop.
            Err(_) if cancel.is_cancelled() => Err(AudioError::Cancelled),
            outcome => outcome,
        }
    }
}

fn clip_voice_path(voice: &VoiceRef) -> Result<&Path, AudioError> {
    match voice {
        VoiceRef::Clip { wav, .. } => Ok(wav),
        _ => Err(AudioError::Engine(
            "IndexTTS-2 needs a reference WAV clip voice; choose a clip narrator".into(),
        )),
    }
}

fn codes_without_eos(mut codes: Vec<u32>) -> Result<Vec<u32>, AudioError> {
    if let Some(stop) = codes.iter().position(|code| *code == EOS_TOKEN) {
        codes.truncate(stop);
    }
    if codes.is_empty() {
        return Err(AudioError::Engine(
            "IndexTTS-2 stopped before generating a mel code".into(),
        ));
    }
    if codes.iter().any(|code| *code >= CODEBOOK_SIZE) {
        return Err(AudioError::Engine(
            "IndexTTS-2 generated a code outside its semantic codebook".into(),
        ));
    }
    Ok(codes)
}

fn segment_seed(base: u64, segment: u64, stream: u64) -> u64 {
    let mut value = base
        .wrapping_add(segment.wrapping_mul(0x9e37_79b9_7f4a_7c15))
        .wrapping_add(stream.wrapping_mul(0xbf58_476d_1ce4_e5b9));
    value = (value ^ (value >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    value ^ (value >> 31)
}

fn gaussian_noise(count: usize, seed: u64) -> Vec<f32> {
    let mut rng = StdRng::seed_from_u64(seed);
    let mut values = Vec::with_capacity(count);
    while values.len() < count {
        let radius = (-2.0 * rng.random::<f64>().max(f64::MIN_POSITIVE).ln()).sqrt();
        let angle = std::f64::consts::TAU * rng.random::<f64>();
        values.push((radius * angle.cos()) as f32);
        if values.len() < count {
            values.push((radius * angle.sin()) as f32);
        }
    }
    values
}

fn join_segment(index: usize, audio: Vec<f32>) -> Vec<f32> {
    if index == 0 {
        return audio;
    }
    let silence = SAMPLE_RATE as usize * INTER_SEGMENT_SILENCE_MS / 1_000;
    let mut chunk = Vec::with_capacity(silence + audio.len());
    chunk.resize(silence, 0.0);
    chunk.extend(audio);
    chunk
}

fn fade_tail_linear(samples: &mut [f32], sample_rate: u32, milliseconds: usize) {
    let fade_len = (sample_rate as usize * milliseconds / 1_000).min(samples.len());
    if fade_len == 0 {
        return;
    }
    if fade_len == 1 {
        samples[samples.len() - 1] = 0.0;
        return;
    }
    let start = samples.len() - fade_len;
    for (index, sample) in samples[start..].iter_mut().enumerate() {
        let gain = 1.0 - index as f32 / (fade_len - 1) as f32;
        *sample *= gain;
    }
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "engine_real_tests.rs"]
mod real_tests;
