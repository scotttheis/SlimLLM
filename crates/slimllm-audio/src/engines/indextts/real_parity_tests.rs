use candle_core::{DType, Device, Tensor};
use safetensors::{Dtype, SafeTensors};

use super::Paths;
use super::campplus::CampPlus;
use super::semantic_codec::SemanticCodec;
use super::w2v_bert::Wav2Vec2Bert;

/// Clip names whose golden features include hidden tensors shaped `[1, T, 1024]`.
pub(super) const CLIPS: [&str; 3] = ["Man01", "Woman11", "Girl04"];

#[test]
#[ignore = "needs the IndexTTS-2 files"]
fn indextts_w2v_bert_matches_clip_hidden_states_on_cpu_and_gpu() {
    let paths = Paths::from_env();
    let mut parity_errors = Vec::new();
    for (device_name, device) in cpu_and_gpu() {
        let model = Wav2Vec2Bert::load(&paths, &device).unwrap();
        for clip_name in CLIPS {
            let clip = GoldenClip::load(&paths, clip_name);
            let features = clip.tensor("input_features", &device);
            let output = model.forward(&features).unwrap();
            for index in [0_usize, 1, 2, 17] {
                let expected = clip.tensor(&format!("hidden_{index}"), &device);
                let actual = &output.hidden_states[index];
                let (max_error, mean_error) = tensor_error(actual, &expected);
                println!(
                    "{clip_name} {device_name} hidden_{index}: max {max_error:.8}, mean {mean_error:.8}"
                );
            }
            let expected = clip.tensor("spk_cond_emb", &device);
            let (max_error, mean_error) = tensor_error(&output.speaker_features, &expected);
            println!(
                "{clip_name} {device_name} normalized hidden_17: max {max_error:.8}, mean {mean_error:.8}"
            );
            if max_error >= 5e-2 || mean_error >= 5e-4 {
                parity_errors.push(format!(
                    "{clip_name} {device_name}: max {max_error}, mean {mean_error}"
                ));
            }
        }
    }
    assert!(
        parity_errors.is_empty(),
        "w2v-BERT parity: {parity_errors:?}"
    );
}

#[test]
#[ignore = "needs the IndexTTS-2 files"]
fn indextts_semantic_codec_matches_clip_indices_and_s_ref_on_cpu_and_gpu() {
    let paths = Paths::from_env();
    let mut parity_errors = Vec::new();
    for (device_name, device) in cpu_and_gpu() {
        let model = SemanticCodec::load(&paths, &device).unwrap();
        for clip_name in CLIPS {
            let clip = GoldenClip::load(&paths, clip_name);
            let input = clip.tensor("spk_cond_emb", &device);
            let encoder_output = model.encoder_features(&input).unwrap();
            let expected_encoder_output = clip.tensor("codec_encoder_out", &device);
            let (encoder_max, encoder_mean) =
                tensor_error(&encoder_output, &expected_encoder_output);
            println!(
                "{clip_name} {device_name} codec encoder: max {encoder_max:.8}, mean {encoder_mean:.8}"
            );
            let golden_encoder_indices = model
                .quantization_distances_from_encoder_features(&expected_encoder_output)
                .unwrap()
                .affine(-1.0, 0.0)
                .unwrap()
                .argmax(1)
                .unwrap()
                .flatten_all()
                .unwrap()
                .to_vec1::<u32>()
                .unwrap();
            let output = model.quantize(&input).unwrap();
            let expected_ids = clip.i64_values("codec_indices");
            for (frame, (&actual, &expected)) in output
                .indices
                .to_device(&Device::Cpu)
                .unwrap()
                .flatten_all()
                .unwrap()
                .to_vec1::<u32>()
                .unwrap()
                .iter()
                .zip(&expected_ids)
                .enumerate()
            {
                if i64::from(actual) != expected {
                    println!(
                        "{clip_name} {device_name} codec frame {frame} encoder max abs = {:.9}",
                        frame_max_error_channel_first(
                            &encoder_output,
                            &expected_encoder_output,
                            frame,
                        )
                    );
                }
            }
            let golden_encoder_equal = golden_encoder_indices
                .iter()
                .zip(&expected_ids)
                .filter(|(actual, expected)| i64::from(**actual) == **expected)
                .count();
            println!(
                "{clip_name} {device_name} golden codec encoder IDs: {:.5}",
                golden_encoder_equal as f64 / expected_ids.len() as f64
            );
            let actual_ids = output.indices.to_device(&Device::Cpu).unwrap();
            let actual_ids = actual_ids.flatten_all().unwrap().to_vec1::<u32>().unwrap();
            let equal = actual_ids
                .iter()
                .zip(expected_ids.iter())
                .filter(|(actual, expected)| i64::from(**actual) == **expected)
                .count();
            let rate = equal as f64 / expected_ids.len() as f64;
            if equal != expected_ids.len() {
                let distances = model.quantization_distances(&input).unwrap();
                let distances = numeric_values(&distances);
                for (frame, (&actual, &expected)) in
                    actual_ids.iter().zip(&expected_ids).enumerate()
                {
                    if i64::from(actual) != expected {
                        let row = &distances[frame * 8192..(frame + 1) * 8192];
                        let expected_distance = row[expected as usize];
                        let actual_distance = row[actual as usize];
                        println!(
                            "{clip_name} {device_name} codec frame {frame}: id {actual} ({actual_distance:.9}) vs {expected} ({expected_distance:.9}), gap {:.9}",
                            expected_distance - actual_distance
                        );
                    }
                }
            }
            let expected = clip.tensor("s_ref", &device);
            let expected_indices = Tensor::from_vec(
                expected_ids
                    .iter()
                    .map(|value| *value as u32)
                    .collect::<Vec<_>>(),
                (1, expected_ids.len()),
                &device,
            )
            .unwrap();
            let expected_reconstruction = model
                .vq2emb(&expected_indices)
                .unwrap()
                .transpose(1, 2)
                .unwrap();
            let golden_id_error = tensor_error(&expected_reconstruction, &expected).0;
            let matched_s_ref_error =
                matching_s_ref_max(&output.s_ref, &expected, &actual_ids, &expected_ids);
            let full_s_ref_error = tensor_error(&output.s_ref, &expected).0;
            println!(
                "{clip_name} {device_name} codec: {rate:.5} indices equal, matched S_ref max {matched_s_ref_error:.8}, golden-id S_ref max {golden_id_error:.8}, full S_ref max {full_s_ref_error:.8}"
            );
            if rate < 0.99 {
                parity_errors.push(format!("{clip_name} {device_name}: {rate:.5} indices"));
            }
            if matched_s_ref_error >= 1e-3 || golden_id_error >= 1e-3 {
                parity_errors.push(format!(
                    "{clip_name} {device_name}: matched S_ref max {matched_s_ref_error}, golden-id S_ref max {golden_id_error}"
                ));
            }
        }
    }
    assert!(
        parity_errors.is_empty(),
        "semantic codec parity: {parity_errors:?}"
    );
}

#[test]
#[ignore = "needs the IndexTTS-2 files"]
fn indextts_campplus_matches_clip_style_on_cpu_and_gpu() {
    let paths = Paths::from_env();
    let mut parity_errors = Vec::new();
    for (device_name, device) in cpu_and_gpu() {
        let model = CampPlus::load(&paths, &device).unwrap();
        for clip_name in CLIPS {
            let clip = GoldenClip::load(&paths, clip_name);
            let samples = clip.f32_values("audio_16k");
            let actual = model.encode(&samples).unwrap();
            let expected = clip.tensor("style", &device);
            let cosine = cosine_similarity(&actual, &expected);
            println!("{clip_name} {device_name} CAMPPlus style cosine = {cosine:.10}");
            if cosine < 0.9999 {
                parity_errors.push(format!("{clip_name} {device_name}: cosine {cosine}"));
            }
        }
    }
    assert!(
        parity_errors.is_empty(),
        "CAMPPlus parity: {parity_errors:?}"
    );
}

/// Returns max and mean absolute error for matching tensors shaped `[...dims]`.
pub(super) fn tensor_error(actual: &Tensor, expected: &Tensor) -> (f32, f32) {
    assert_eq!(actual.dims(), expected.dims());
    let actual = numeric_values(actual);
    let expected = numeric_values(expected);
    let mut max_error = 0.0_f32;
    let mut sum_error = 0.0_f64;
    for (actual, expected) in actual.iter().zip(&expected) {
        let error = (actual - expected).abs();
        max_error = max_error.max(error);
        sum_error += f64::from(error);
    }
    (max_error, (sum_error / actual.len() as f64) as f32)
}

/// Compares matching codec frames in `[1, T, 1024]` `S_ref` tensors.
pub(super) fn matching_s_ref_max(
    actual: &Tensor,
    expected: &Tensor,
    actual_ids: &[u32],
    expected_ids: &[i64],
) -> f32 {
    assert_eq!(actual.dims(), [1, actual_ids.len(), 1024]);
    assert_eq!(expected.dims(), actual.dims());
    assert_eq!(expected_ids.len(), actual_ids.len());
    let actual_values = numeric_values(actual);
    let expected_values = numeric_values(expected);
    let mut max_error = 0.0_f32;
    for frame in 0..actual_ids.len() {
        if i64::from(actual_ids[frame]) == expected_ids[frame] {
            let start = frame * 1024;
            for dimension in 0..1024 {
                max_error = max_error.max(
                    (actual_values[start + dimension] - expected_values[start + dimension]).abs(),
                );
            }
        }
    }
    max_error
}

fn frame_max_error_channel_first(actual: &Tensor, expected: &Tensor, frame: usize) -> f32 {
    let (batch, channels, frames) = actual.dims3().unwrap();
    assert_eq!(batch, 1);
    assert_eq!(expected.dims(), actual.dims());
    assert!(frame < frames);
    let actual = numeric_values(actual);
    let expected = numeric_values(expected);
    (0..channels)
        .map(|channel| {
            (actual[channel * frames + frame] - expected[channel * frames + frame]).abs()
        })
        .fold(0.0, f32::max)
}

/// Flattens a tensor with shape `[...dims]` into F32 values on the CPU.
pub(super) fn numeric_values(tensor: &Tensor) -> Vec<f32> {
    tensor
        .to_device(&Device::Cpu)
        .unwrap()
        .to_dtype(DType::F32)
        .unwrap()
        .flatten_all()
        .unwrap()
        .to_vec1()
        .unwrap()
}

/// Returns cosine similarity for matching embedding tensors, commonly `[1, 192]`.
pub(super) fn cosine_similarity(actual: &Tensor, expected: &Tensor) -> f64 {
    let actual = numeric_values(actual);
    let expected = numeric_values(expected);
    let (mut dot, mut actual_norm, mut expected_norm) = (0.0_f64, 0.0_f64, 0.0_f64);
    for (&actual, &expected) in actual.iter().zip(&expected) {
        dot += f64::from(actual) * f64::from(expected);
        actual_norm += f64::from(actual).powi(2);
        expected_norm += f64::from(expected).powi(2);
    }
    dot / (actual_norm * expected_norm).sqrt()
}

/// Returns CPU and CUDA devices for model outputs such as `[1, T, 1024]`.
pub(super) fn cpu_and_gpu() -> [(&'static str, Device); 2] {
    [
        ("cpu", Device::Cpu),
        (
            "gpu",
            Device::new_cuda(0).expect("IndexTTS parity requires CUDA device 0"),
        ),
    ]
}

/// Decoded real-clip golden data containing tensors such as `[1, T, 1024]`.
pub(super) struct GoldenClip {
    /// The clip name that identifies the matching `clip_<name>.safetensors` file.
    pub(super) name: &'static str,
    bytes: Vec<u8>,
}

impl GoldenClip {
    /// Loads a clip golden containing audio arrays and feature tensors such as `[1, T, 1024]`.
    pub(super) fn load(paths: &Paths, name: &'static str) -> Self {
        let path = paths.golden_clip(name);
        assert!(
            path.is_file(),
            "missing real-clip golden {}",
            path.display()
        );
        Self {
            name,
            bytes: std::fs::read(path).unwrap(),
        }
    }

    /// Loads a named tensor, preserving its stored shape such as `[1, T, 1024]`.
    pub(super) fn tensor(&self, name: &str, device: &Device) -> Tensor {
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

    /// Loads named F32 values from audio `[samples]` or feature `[1, T, 1024]` tensors.
    pub(super) fn f32_values(&self, name: &str) -> Vec<f32> {
        let tensors = SafeTensors::deserialize(&self.bytes).unwrap();
        let view = tensors.tensor(name).unwrap();
        assert_eq!(view.dtype(), Dtype::F32, "{} {name}", self.name);
        view.data()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|bytes| f32::from_le_bytes(*bytes))
            .collect()
    }

    /// Loads codec indices shaped `[1, T]` as I64 values.
    pub(super) fn i64_values(&self, name: &str) -> Vec<i64> {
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
