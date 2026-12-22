use std::time::Instant;

use candle_core::{DType, Device, Tensor};
use safetensors::{Dtype, SafeTensors};

use super::super::Paths;
use super::super::real_parity_tests::{GoldenClip, cpu_and_gpu, tensor_error};
use super::S2Mel;
use crate::traits::Cancel;

const CLIPS: [&str; 2] = ["Man01", "Woman11"];

#[test]
#[ignore = "needs the IndexTTS-2 files"]
fn indextts_s2mel_gpt_layer_matches_official() {
    let paths = Paths::from_env();
    for (device_name, device) in cpu_and_gpu() {
        let model = S2Mel::load(&paths, &device).unwrap();
        for clip_name in CLIPS {
            let golden = S2MelGolden::load(&paths, clip_name);
            let latent = golden.tensor("gpt_latent", &device);
            let expected = golden.tensor("gpt_layer_out", &device);
            let actual = model.gpt_layer(&latent).unwrap();
            let (max_error, mean_error) = tensor_error(&actual, &expected);
            println!(
                "{clip_name} {device_name} S2Mel gpt_layer: max {max_error:.8}, mean {mean_error:.8}"
            );
            assert!(
                max_error < 1e-3,
                "{clip_name} {device_name}: max {max_error}"
            );
        }
    }
}

#[test]
#[ignore = "needs the IndexTTS-2 files"]
fn indextts_s2mel_estimator_step_matches_official() {
    let paths = Paths::from_env();
    let mut parity_errors = Vec::new();
    for (device_name, device) in cpu_and_gpu() {
        let model = S2Mel::load(&paths, &device).unwrap();
        for clip_name in CLIPS {
            let golden = S2MelGolden::load(&paths, clip_name);
            let x = golden.tensor("est_x", &device);
            let prompt_x = golden.tensor("est_prompt_x", &device);
            let valid_lengths = golden
                .i64_values("est_x_lens")
                .into_iter()
                .map(|length| usize::try_from(length).unwrap())
                .collect::<Vec<_>>();
            let time = golden.tensor("est_t", &device);
            let style = golden.tensor("est_style", &device);
            let condition = golden.tensor("est_mu", &device);
            let expected = golden.tensor("est_out", &device);
            let actual = model
                .cfm
                .estimate(&x, &prompt_x, &valid_lengths, &time, &style, &condition)
                .unwrap();
            let (max_error, mean_error) = tensor_error(&actual, &expected);
            println!(
                "{clip_name} {device_name} S2Mel estimator: max {max_error:.8}, mean {mean_error:.8}"
            );
            if max_error >= 2e-3 {
                let actual_values = actual.flatten_all().unwrap().to_vec1::<f32>().unwrap();
                let expected_values = expected.flatten_all().unwrap().to_vec1::<f32>().unwrap();
                let (max_index, (actual_value, expected_value)) = actual_values
                    .iter()
                    .zip(&expected_values)
                    .enumerate()
                    .max_by(
                        |(_, (left_actual, left_expected)), (_, (right_actual, right_expected))| {
                            (**left_actual - **left_expected)
                                .abs()
                                .total_cmp(&(**right_actual - **right_expected).abs())
                        },
                    )
                    .unwrap();
                let (_, channels, frames) = actual.dims3().unwrap();
                let batch_index = max_index / (channels * frames);
                let channel_index = (max_index / frames) % channels;
                let frame_index = max_index % frames;
                println!(
                    "{clip_name} {device_name} S2Mel estimator max location [{},{},{}]: actual {actual_value:.8}, expected {expected_value:.8}",
                    batch_index, channel_index, frame_index
                );
                for frame in frame_index.saturating_sub(2)..(frame_index + 3).min(frames) {
                    let index = (batch_index * channels + channel_index) * frames + frame;
                    println!(
                        "{clip_name} {device_name} S2Mel estimator channel {channel_index}, frame {frame}: error {:.8}",
                        (actual_values[index] - expected_values[index]).abs()
                    );
                }
            }
            if max_error >= 2e-3 {
                parity_errors.push(format!("{clip_name} {device_name}: max {max_error}"));
            }
        }
    }
    assert!(
        parity_errors.is_empty(),
        "S2Mel estimator parity: {parity_errors:?}"
    );
}

#[test]
#[ignore = "needs the IndexTTS-2 files"]
fn indextts_s2mel_cfm_mel_matches_official() {
    let paths = Paths::from_env();
    for (device_name, device) in cpu_and_gpu().into_iter().filter(|(name, _)| *name == "gpu") {
        // CPU CFM takes over an hour; the estimator test covers CPU
        let model = S2Mel::load(&paths, &device).unwrap();
        for clip_name in CLIPS {
            let golden = S2MelGolden::load(&paths, clip_name);
            let clip = GoldenClip::load(&paths, clip_name);
            let codes = golden.i64_values("codes");
            let codes = Tensor::from_vec(codes.clone(), (1, codes.len()), &device).unwrap();
            let gpt_latent = golden.tensor("gpt_latent", &device);
            let vq2emb = golden.tensor("vq2emb", &device);
            let projected = model.gpt_layer(&gpt_latent).unwrap();
            let expected_projected = golden.tensor("gpt_layer_out", &device);
            let (projection_error, _) = tensor_error(&projected, &expected_projected);
            let s_infer = vq2emb
                .transpose(1, 2)
                .unwrap()
                .broadcast_add(&projected)
                .unwrap();
            let expected_s_infer = golden.tensor("s_infer", &device);
            let (semantic_error, _) = tensor_error(&s_infer, &expected_s_infer);

            let target_frames = (codes.dims2().unwrap().1 as f32 * 1.72_f32).floor() as usize;
            let expected_target_frames =
                usize::try_from(golden.i64_values("target_lengths")[0]).unwrap();
            assert_eq!(
                target_frames, expected_target_frames,
                "{clip_name} target length"
            );
            let condition = model
                .length_regulator
                .forward(&s_infer, target_frames)
                .unwrap();
            let expected_condition = golden.tensor("cond", &device);
            let (regulator_error, _) = tensor_error(&condition, &expected_condition);
            let prompt_condition = clip.tensor("prompt_condition", &device);
            let ref_mel = clip.tensor("ref_mel", &device);
            let style = clip.tensor("style", &device);
            let mu = Tensor::cat(&[&prompt_condition, &condition], 1).unwrap();
            let expected_mu = golden.tensor("mu", &device);
            let (mu_error, _) = tensor_error(&mu, &expected_mu);
            let noise = golden.tensor("noise_z", &device);
            let start = Instant::now();
            let mel = model
                .generate_mel(
                    &codes,
                    &gpt_latent,
                    &vq2emb,
                    &prompt_condition,
                    &ref_mel,
                    &style,
                    &noise,
                    &Cancel::new(),
                )
                .unwrap();
            let _synchronized = mel
                .to_device(&Device::Cpu)
                .unwrap()
                .flatten_all()
                .unwrap()
                .to_vec1::<f32>()
                .unwrap();
            let elapsed = start.elapsed();
            let expected_mel = golden.tensor("mel", &device);
            let (mel_error, mel_mean_error) = tensor_error(&mel, &expected_mel);
            let prompt_frames = ref_mel.dims3().unwrap().2;
            let zero_prompt = Tensor::zeros((1, 80, prompt_frames), DType::F32, &device).unwrap();
            let full = Tensor::cat(&[&zero_prompt, &mel], 2).unwrap();
            let expected_full = golden.tensor("cfm_out_full", &device);
            let (cfm_error, cfm_mean_error) = tensor_error(&full, &expected_full);
            println!(
                "{clip_name} {device_name} S2Mel parity: gpt_layer {projection_error:.8}, s_infer {semantic_error:.8}, length_regulator {regulator_error:.8}, mu {mu_error:.8}, CFM full {cfm_error:.8} (mean {cfm_mean_error:.8}), mel {mel_error:.8} (mean {mel_mean_error:.8})"
            );
            if clip_name == "Man01" && device_name == "gpu" {
                println!(
                    "Man01 gpu S2Mel CFM 25-step time: {:.3} s",
                    elapsed.as_secs_f64()
                );
            }
            assert!(
                projection_error < 1e-3,
                "{clip_name} GPT layer max {projection_error}"
            );
            assert!(
                semantic_error < 1e-3,
                "{clip_name} S_infer max {semantic_error}"
            );
            assert!(
                regulator_error < 1e-3,
                "{clip_name} regulator max {regulator_error}"
            );
            assert!(mu_error < 1e-3, "{clip_name} mu max {mu_error}");
            assert!(cfm_error < 1e-2, "{clip_name} CFM max {cfm_error}");
            assert!(mel_error < 1e-2, "{clip_name} mel max {mel_error}");
        }
    }
}

struct S2MelGolden {
    name: &'static str,
    bytes: Vec<u8>,
}

impl S2MelGolden {
    fn load(paths: &Paths, name: &'static str) -> Self {
        let path = paths.golden_s2mel(name);
        assert!(path.is_file(), "missing S2Mel golden {}", path.display());
        Self {
            name,
            bytes: std::fs::read(path).unwrap(),
        }
    }

    fn tensor(&self, name: &str, device: &Device) -> Tensor {
        let tensors = SafeTensors::deserialize(&self.bytes).unwrap();
        let view = tensors.tensor(name).unwrap();
        assert_eq!(view.dtype(), Dtype::F32, "{} {name}", self.name);
        let values = view
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|bytes| f32::from_le_bytes(*bytes))
            .collect::<Vec<_>>();
        Tensor::from_vec(values, view.shape().to_vec(), device).unwrap()
    }

    fn i64_values(&self, name: &str) -> Vec<i64> {
        let tensors = SafeTensors::deserialize(&self.bytes).unwrap();
        let view = tensors.tensor(name).unwrap();
        assert_eq!(view.dtype(), Dtype::I64, "{} {name}", self.name);
        view.data()
            .as_chunks::<8>()
            .0
            .iter()
            .map(|bytes| i64::from_le_bytes(*bytes))
            .collect()
    }
}
