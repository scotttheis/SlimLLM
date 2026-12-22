#![allow(clippy::chunks_exact_to_as_chunks)] // test helpers read fixed-size little-endian words
//! Ignored parity tests against the supplied F32 UnifiedVoice goldens.

use std::time::Instant;

use candle_core::{DType, Device, Tensor};
use safetensors::SafeTensors;
use safetensors::tensor::Dtype;

use super::decoder::GptDecoder;
use super::generate;
use super::generate::{GenerationOutput, SamplingOptions};
use super::perceiver::UnifiedVoiceConditioner;
use crate::engines::indextts::real_parity_tests::{GoldenClip, tensor_error};
use crate::engines::indextts::{Paths, weights::open_safetensors_with_dtype};
use crate::traits::Cancel;

const CLIPS: [&str; 2] = ["Man01", "Woman11"];

#[test]
#[ignore = "needs the IndexTTS-2 files"]
fn speaker_latents_match_official() {
    let paths = Paths::from_env();
    let builder =
        open_safetensors_with_dtype(&paths.gpt_weights(), &Device::Cpu, DType::F32).unwrap();
    let conditioner = UnifiedVoiceConditioner::load(builder).unwrap();
    let mut failed_clips = Vec::new();
    for clip_name in CLIPS {
        let clip = GoldenClip::load(&paths, clip_name);
        let speech_features = clip.tensor("spk_cond_emb", &Device::Cpu);
        let actual = conditioner.speaker_latents(&speech_features).unwrap();
        let expected = GptGolden::load(&paths, clip_name).tensor("speaker_latents", &Device::Cpu);
        let (max_error, mean_error) = tensor_error(&actual, &expected);
        println!("{clip_name} CPU F32 speaker_latents: max {max_error:.8}, mean {mean_error:.8}");
        if max_error >= 2e-2 {
            failed_clips.push((clip_name, max_error));
        }
    }
    assert!(
        failed_clips.is_empty(),
        "speaker latent parity failures: {failed_clips:?}"
    );
}

#[test]
#[ignore = "needs the IndexTTS-2 files"]
fn emovec_matches_official() {
    let paths = Paths::from_env();
    let builder =
        open_safetensors_with_dtype(&paths.gpt_weights(), &Device::Cpu, DType::F32).unwrap();
    let conditioner = UnifiedVoiceConditioner::load(builder).unwrap();
    for clip_name in CLIPS {
        let clip = GoldenClip::load(&paths, clip_name);
        let speech_features = clip.tensor("spk_cond_emb", &Device::Cpu);
        let actual = conditioner.emotion_vector(&speech_features).unwrap();
        let expected = GptGolden::load(&paths, clip_name).tensor("emovec", &Device::Cpu);
        let (max_error, mean_error) = tensor_error(&actual, &expected);
        println!("{clip_name} CPU F32 emovec: max {max_error:.8}, mean {mean_error:.8}");
        assert!(max_error < 1e-3, "{clip_name} emovec max error {max_error}");
    }
}

#[test]
#[ignore = "needs the IndexTTS-2 files"]
fn greedy_codes_match_official() {
    let paths = Paths::from_env();
    let builder =
        open_safetensors_with_dtype(&paths.gpt_weights(), &Device::Cpu, DType::F32).unwrap();
    let decoder = GptDecoder::load(builder, DType::F32).unwrap();
    let options = SamplingOptions {
        num_beams: 1,
        do_sample: false,
        max_mel_tokens: 51,
        ..SamplingOptions::default()
    };
    for clip_name in CLIPS {
        let golden = GptGolden::load(&paths, clip_name);
        let speaker_latents = golden.tensor("speaker_latents", &Device::Cpu);
        let emovec = golden.tensor("emovec", &Device::Cpu);
        let text_ids = golden.u32_values("text_ids");
        let prepared = decoder
            .prepare_inputs(&speaker_latents, &emovec, &text_ids)
            .unwrap();
        let expected_inputs = golden.tensor("inputs_embeds", &Device::Cpu);
        let (embed_max, embed_mean) = tensor_error(&prepared.embeddings, &expected_inputs);
        println!("{clip_name} CPU F32 GPT inputs_embeds: max {embed_max:.8}, mean {embed_mean:.8}");
        assert!(
            embed_max < 1e-3,
            "{clip_name} input embedding max error {embed_max}"
        );

        let actual = generate::generate(&decoder, &prepared, &options, &Cancel::new()).unwrap();
        let expected_codes = golden.u32_values("codes");
        assert!(
            actual.codes.len() >= 50,
            "{clip_name} generated fewer than 50 codes"
        );
        assert_eq!(
            &actual.codes[..50],
            &expected_codes[..50],
            "{clip_name} greedy codes"
        );
        let (logit_error, id_mismatches) = compare_top5(&actual, &golden);
        println!(
            "{clip_name} CPU F32 GPT raw top-five logits: max abs {logit_error:.8}, id mismatches {id_mismatches}/250"
        );
    }
}

#[test]
#[ignore = "needs the IndexTTS-2 files"]
fn latent_pass_matches_official() {
    let paths = Paths::from_env();
    let builder =
        open_safetensors_with_dtype(&paths.gpt_weights(), &Device::Cpu, DType::F32).unwrap();
    let decoder = GptDecoder::load(builder, DType::F32).unwrap();
    for clip_name in CLIPS {
        let golden = GptGolden::load(&paths, clip_name);
        let speaker_latents = golden.tensor("speaker_latents", &Device::Cpu);
        let emovec = golden.tensor("emovec", &Device::Cpu);
        let text_ids = golden.u32_values("text_ids");
        let codes = golden.u32_values("codes");
        assert_eq!(codes.last(), Some(&8193), "{clip_name} golden stop token");
        let actual = decoder
            .latent_pass(
                &speaker_latents,
                &emovec,
                &text_ids,
                &codes[..codes.len() - 1],
            )
            .unwrap();
        let expected = golden.tensor("latent", &Device::Cpu);
        let (max_error, mean_error) = tensor_error(&actual, &expected);
        println!("{clip_name} CPU F32 latent pass: max {max_error:.8}, mean {mean_error:.8}");
        assert!(max_error < 5e-3, "{clip_name} latent max error {max_error}");
    }
}

#[test]
#[ignore = "needs the IndexTTS-2 files"]
fn cuda_beam3_f16_tokens_per_second() {
    let paths = Paths::from_env();
    let device = Device::new_cuda(0).expect("IndexTTS GPU benchmark requires CUDA device 0");
    let builder = open_safetensors_with_dtype(&paths.gpt_weights(), &device, DType::F16).unwrap();
    let decoder = GptDecoder::load(builder, DType::F16).unwrap();
    let golden = GptGolden::load(&paths, "Man01");
    let prepared = decoder
        .prepare_inputs(
            &golden.tensor("speaker_latents", &device),
            &golden.tensor("emovec", &device),
            &golden.u32_values("text_ids"),
        )
        .unwrap();
    let options = SamplingOptions {
        seed: Some(17),
        ..SamplingOptions::default()
    };
    let started = Instant::now();
    let output = generate::generate(&decoder, &prepared, &options, &Cancel::new()).unwrap();
    let seconds = started.elapsed().as_secs_f64();
    let generated_tokens = output
        .codes
        .iter()
        .filter(|&&token| token != options.eos_token_id)
        .count();
    let tokens_per_second = generated_tokens as f64 / seconds;
    println!(
        "Man01 CUDA F16 GPT num_beams=3: {generated_tokens} mel tokens in {seconds:.3}s = {tokens_per_second:.2} tokens/s"
    );
    assert!(!output.codes.is_empty());
}

fn compare_top5(actual: &GenerationOutput, expected: &GptGolden) -> (f32, usize) {
    let expected_values = expected.f32_values("logits_top5_values");
    let expected_ids = expected.i64_values("logits_top5_ids");
    let mut max_error = 0.0_f32;
    let mut id_mismatches = 0;
    for (step, logits) in actual.logits_top5.iter().take(50).enumerate() {
        for column in 0..5 {
            let offset = step * 5 + column;
            max_error = max_error.max((logits.values[column] - expected_values[offset]).abs());
            if i64::from(logits.ids[column]) != expected_ids[offset] {
                id_mismatches += 1;
            }
        }
    }
    (max_error, id_mismatches)
}

struct GptGolden {
    name: &'static str,
    bytes: Vec<u8>,
}

impl GptGolden {
    fn load(paths: &Paths, name: &'static str) -> Self {
        let path = paths.golden_gpt(name);
        assert!(path.is_file(), "missing GPT golden {}", path.display());
        Self {
            name,
            bytes: std::fs::read(path).unwrap(),
        }
    }

    fn tensor(&self, tensor_name: &str, device: &Device) -> Tensor {
        let tensors = SafeTensors::deserialize(&self.bytes).unwrap();
        let view = tensors.tensor(tensor_name).unwrap();
        assert_eq!(view.dtype(), Dtype::F32, "{} {tensor_name}", self.name);
        let values = view
            .data()
            .chunks_exact(4)
            .map(|bytes| f32::from_le_bytes(bytes.try_into().unwrap()))
            .collect::<Vec<_>>();
        Tensor::from_vec(values, view.shape().to_vec(), device).unwrap()
    }

    fn f32_values(&self, tensor_name: &str) -> Vec<f32> {
        let tensors = SafeTensors::deserialize(&self.bytes).unwrap();
        let view = tensors.tensor(tensor_name).unwrap();
        assert_eq!(view.dtype(), Dtype::F32, "{} {tensor_name}", self.name);
        view.data()
            .chunks_exact(4)
            .map(|bytes| f32::from_le_bytes(bytes.try_into().unwrap()))
            .collect()
    }

    fn i64_values(&self, tensor_name: &str) -> Vec<i64> {
        let tensors = SafeTensors::deserialize(&self.bytes).unwrap();
        let view = tensors.tensor(tensor_name).unwrap();
        assert_eq!(view.dtype(), Dtype::I64, "{} {tensor_name}", self.name);
        view.data()
            .chunks_exact(8)
            .map(|bytes| i64::from_le_bytes(bytes.try_into().unwrap()))
            .collect()
    }

    fn u32_values(&self, tensor_name: &str) -> Vec<u32> {
        self.i64_values(tensor_name)
            .into_iter()
            .map(|token| u32::try_from(token).unwrap())
            .collect()
    }
}
