use std::path::{Path, PathBuf};

use candle_core::Device;
use safetensors::{Dtype, SafeTensors};

use super::SpeakerEncoder;

#[test]
#[ignore = "needs the real model files"]
fn speaker_vector_matches_official_06b() {
    check_speaker_vectors("0.6b", "SLIMLLM_QWEN_BASE_06B", "Qwen3-TTS-0.6B-Base", 1024);
}

#[test]
#[ignore = "needs the real model files"]
fn speaker_vector_matches_official_17b() {
    check_speaker_vectors("1.7b", "SLIMLLM_QWEN_BASE_17B", "Qwen3-TTS-1.7B-Base", 2048);
}

fn check_speaker_vectors(size: &str, variable: &str, folder: &str, enc_dim: usize) {
    let model_dir = std::env::var_os(variable)
        .map(PathBuf::from)
        .unwrap_or_else(|| Path::new("C:/Models/Audio").join(folder));
    let device = Device::new_cuda(0).unwrap();
    let encoder = SpeakerEncoder::load(&model_dir, &device).unwrap();
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clone");
    for clip in ["Man01", "Woman11", "Girl04"] {
        let bytes = std::fs::read(fixtures.join(format!("{clip}_mel.safetensors"))).unwrap();
        let fixture = SafeTensors::deserialize(&bytes).unwrap();
        let pcm = fixture.tensor("pcm16").unwrap();
        assert_eq!(pcm.dtype(), Dtype::I16);
        let samples: Vec<f32> = pcm
            .data()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| f32::from(i16::from_le_bytes([pair[0], pair[1]])) / 32768.0)
            .collect();
        let bytes = std::fs::read(fixtures.join(format!("{clip}_{size}.safetensors"))).unwrap();
        let fixture = SafeTensors::deserialize(&bytes).unwrap();
        let expected = fixture.tensor("speaker_embedding").unwrap();
        assert_eq!(expected.dtype(), Dtype::F32);
        assert_eq!(expected.shape(), [enc_dim]);
        let expected: Vec<f32> = expected
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|bytes| f32::from_le_bytes(*bytes))
            .collect();
        let actual = encoder.encode(&samples).unwrap();
        assert_eq!(actual.len(), enc_dim);
        let (mut max_abs, mut dot, mut actual_norm, mut expected_norm) =
            (0_f32, 0_f64, 0_f64, 0_f64);
        for (&actual, &expected) in actual.iter().zip(&expected) {
            assert!(
                actual.is_finite(),
                "{clip} {size}: nonfinite speaker vector"
            );
            max_abs = max_abs.max((actual - expected).abs());
            dot += f64::from(actual) * f64::from(expected);
            actual_norm += f64::from(actual).powi(2);
            expected_norm += f64::from(expected).powi(2);
        }
        let cosine = dot / (actual_norm * expected_norm).sqrt();
        println!("{clip} {size}: speaker max abs = {max_abs:.9}, cosine = {cosine:.12}");
        assert!(cosine >= 0.9999, "{clip} {size}: cosine {cosine}");
        assert!(max_abs < 2e-3, "{clip} {size}: max abs {max_abs}");
    }
}
