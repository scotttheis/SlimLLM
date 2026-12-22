use std::path::Path;

use candle_core::Tensor;
use safetensors::{Dtype, SafeTensors};

use super::audio_in::{prepare_audio, resample_mono};
use super::fbank::{kaldi_fbank, seamless_m4t_features};
use super::mel22k::mel_spectrogram;

fn fixture() -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/indextts/audio_front.safetensors");
    std::fs::read(path).unwrap()
}

fn f32_values(bytes: &[u8], name: &str) -> Vec<f32> {
    let tensors = SafeTensors::deserialize(bytes).unwrap();
    let tensor = tensors.tensor(name).unwrap();
    assert_eq!(tensor.dtype(), Dtype::F32, "{name}");
    tensor
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|value| f32::from_le_bytes(*value))
        .collect()
}

fn max_abs(actual: &[f32], expected: &[f32]) -> f32 {
    assert_eq!(actual.len(), expected.len());
    actual
        .iter()
        .zip(expected)
        .map(|(actual, expected)| (actual - expected).abs())
        .fold(0.0, f32::max)
}

fn snr_db(actual: &[f32], expected: &[f32]) -> f64 {
    assert_eq!(actual.len(), expected.len());
    let (signal, noise) = actual.iter().zip(expected).fold(
        (0.0_f64, 0.0_f64),
        |(signal, noise), (actual, expected)| {
            (
                signal + f64::from(*expected).powi(2),
                noise + f64::from(*actual - *expected).powi(2),
            )
        },
    );
    10.0 * (signal / noise).log10()
}

fn tensor_values(tensor: &Tensor) -> Vec<f32> {
    tensor.flatten_all().unwrap().to_vec1().unwrap()
}

#[test]
fn indextts_resample_22050_to_16000_matches_torchaudio_fixture() {
    let bytes = fixture();
    let audio_22k = f32_values(&bytes, "audio_22k");
    let expected = f32_values(&bytes, "audio_16k");
    let actual = resample_mono(&audio_22k, 22_050, 16_000).unwrap();
    let error = max_abs(&actual, &expected);
    println!("22050->16000 max abs = {error:.9}");
    assert!(error < 1e-5, "max abs error {error}");
}

#[test]
fn indextts_resample_24000_to_22050_matches_librosa_fixture_snr() {
    let bytes = fixture();
    let audio_24k = f32_values(&bytes, "audio_24k");
    let expected = f32_values(&bytes, "librosa_24k_to_22k");
    let actual = resample_mono(&audio_24k, 24_000, 22_050).unwrap();
    let snr = snr_db(&actual, &expected);
    println!("24000->22050 SNR = {snr:.3} dB");
    assert!(snr >= 40.0, "SNR is {snr:.3} dB");
}

#[test]
fn indextts_prepare_audio_builds_the_two_reference_rates() {
    let bytes = fixture();
    let audio_24k = f32_values(&bytes, "audio_24k");
    let expected_22k = f32_values(&bytes, "librosa_24k_to_22k");
    let actual = prepare_audio(&audio_24k, 24_000).unwrap();
    let expected_16k = resample_mono(&actual.audio_22k, 22_050, 16_000).unwrap();
    assert_eq!(actual.audio_22k.len(), expected_22k.len());
    assert_eq!(actual.audio_16k.len(), expected_16k.len());
    let audio_22k_snr = snr_db(&actual.audio_22k, &expected_22k);
    println!("prepared 24000->22050 SNR = {audio_22k_snr:.3} dB");
    assert!(audio_22k_snr >= 40.0, "SNR is {audio_22k_snr:.3} dB");
    assert!(max_abs(&actual.audio_16k, &expected_16k) < 1e-5);
}

#[test]
fn indextts_kaldi_fbank_matches_fixture() {
    let bytes = fixture();
    let audio_16k = f32_values(&bytes, "audio_16k");
    let expected = f32_values(&bytes, "kaldi_fbank");
    let actual = kaldi_fbank(&audio_16k).unwrap();
    assert_eq!(actual.dims(), [78, 80]);
    let error = max_abs(&tensor_values(&actual), &expected);
    println!("Kaldi fbank max abs = {error:.9}");
    assert!(error < 1e-3, "max abs error {error}");
}

#[test]
fn indextts_seamless_features_match_fixture() {
    let bytes = fixture();
    let audio_16k = f32_values(&bytes, "audio_16k");
    let expected = f32_values(&bytes, "seamless_features");
    let actual = seamless_m4t_features(&audio_16k).unwrap();
    assert_eq!(actual.input_features.dims(), [1, 39, 160]);
    assert_eq!(actual.attention_mask.dims(), [1, 39]);
    assert!(
        tensor_values(&actual.attention_mask)
            .iter()
            .all(|value| *value == 1.0)
    );
    let error = max_abs(&tensor_values(&actual.input_features), &expected);
    println!("SeamlessM4T features max abs = {error:.9}");
    assert!(error < 1e-3, "max abs error {error}");
}

#[test]
fn indextts_mel22k_matches_fixture() {
    let bytes = fixture();
    let audio_22k = f32_values(&bytes, "audio_22k");
    let expected = f32_values(&bytes, "mel22k");
    let actual = mel_spectrogram(&audio_22k).unwrap();
    assert_eq!(actual.dims(), [1, 80, 68]);
    let error = max_abs(&tensor_values(&actual), &expected);
    println!("mel22k max abs = {error:.9}");
    assert!(error < 1e-3, "max abs error {error}");
}

#[test]
fn indextts_weight_norm_folds_output_channel_magnitudes() {
    let device = candle_core::Device::Cpu;
    let weight_v = Tensor::from_vec(vec![3.0_f32, 4.0, 0.0, 2.0], (2, 2, 1), &device).unwrap();
    let weight_g = Tensor::from_vec(vec![10.0_f32, 6.0], (2, 1, 1), &device).unwrap();
    let folded = super::weights::fold_weight_norm(&weight_v, &weight_g, 0).unwrap();
    let actual = tensor_values(&folded);
    assert_eq!(actual, [6.0, 8.0, 0.0, 6.0]);
}

#[test]
fn indextts_relative_key_bucket_clamps_left_and_right_distances() {
    use super::w2v_bert_layers::relative_position_bucket;
    assert_eq!(relative_position_bucket(4, 4, 64, 8), 64);
    assert_eq!(relative_position_bucket(4, 12, 64, 8), 72);
    assert_eq!(relative_position_bucket(4, 200, 64, 8), 72);
    assert_eq!(relative_position_bucket(100, 0, 64, 8), 0);
    assert_eq!(relative_position_bucket(4, 0, 64, 8), 60);
}
