use std::path::{Path, PathBuf};

use candle_core::{Device, Tensor};
use safetensors::tensor::{Dtype, SafeTensors, TensorView};

use super::{ClipCodeEncoder, interleave_rotary_rows};

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clone")
}

fn base_model_dir() -> PathBuf {
    std::env::var_os("SLIMLLM_QWEN_BASE_06B")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:/Models/Audio/Qwen3-TTS-0.6B-Base"))
}

fn fixture_codes(view: &TensorView<'_>) -> Vec<[u32; 16]> {
    assert_eq!(view.shape().len(), 2);
    assert_eq!(view.shape()[1], 16);
    let values = match view.dtype() {
        Dtype::I64 => view
            .data()
            .as_chunks::<8>()
            .0
            .iter()
            .map(|bytes| u32::try_from(i64::from_le_bytes(*bytes)).unwrap())
            .collect::<Vec<_>>(),
        Dtype::U32 => view
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|bytes| u32::from_le_bytes(*bytes))
            .collect::<Vec<_>>(),
        dtype => panic!("expected integer codec IDs, got {dtype:?}"),
    };
    values
        .as_chunks::<16>()
        .0
        .iter()
        .map(|values| {
            let mut frame = [0_u32; 16];
            frame.copy_from_slice(values);
            frame
        })
        .collect()
}

fn fixture_samples(clip: &str) -> Vec<f32> {
    let bytes = std::fs::read(fixture_dir().join(format!("{clip}_mel.safetensors"))).unwrap();
    let fixture = SafeTensors::deserialize(&bytes).unwrap();
    let pcm = fixture.tensor("pcm16").unwrap();
    assert_eq!(pcm.dtype(), Dtype::I16);
    pcm.data()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|bytes| f32::from(i16::from_le_bytes(*bytes)) / 32768.0)
        .collect()
}

fn compare_codes(actual: &[[u32; 16]], expected: &[[u32; 16]], label: &str) {
    assert_eq!(actual.len(), expected.len(), "{label} frame count");
    assert!(!actual.is_empty(), "{label} has no codec frames");
    let mut matches = [0_usize; 16];
    for (actual_frame, expected_frame) in actual.iter().zip(expected) {
        for group in 0..16 {
            matches[group] += usize::from(actual_frame[group] == expected_frame[group]);
        }
    }
    let rates: [f64; 16] = std::array::from_fn(|group| matches[group] as f64 / actual.len() as f64);
    let group_zero = rates[0];
    let min_other_group = rates[1..].iter().copied().fold(1.0_f64, f64::min);
    let all_groups = matches.iter().sum::<usize>() as f64 / (actual.len() * 16) as f64;
    println!(
        "{label}: group 0 {:.2}%, lowest other group {:.2}%, all groups {:.2}%",
        group_zero * 100.0,
        min_other_group * 100.0,
        all_groups * 100.0
    );
    assert!(group_zero >= 0.98, "{label} group 0: {group_zero:.2}%");
    assert!(
        rates[1..].iter().all(|rate| *rate >= 0.90),
        "{label} a codec group matched below 90%: {rates:?}"
    );
}

fn compare_fixture_codes(actual: &[[u32; 16]], clip: &str, suffix: &str, key: &str) {
    let bytes = std::fs::read(fixture_dir().join(format!("{clip}_{suffix}.safetensors"))).unwrap();
    let fixture = SafeTensors::deserialize(&bytes).unwrap();
    compare_codes(actual, &fixture_codes(&fixture.tensor(key).unwrap()), key);
}

#[test]
fn mimi_qwen_rope_projection_rows_are_interleaved_per_head() -> candle_core::Result<()> {
    let tensor = Tensor::from_vec((0_u32..8).collect(), (8, 1), &Device::Cpu)?;
    let reordered = interleave_rotary_rows(&tensor, 2)?;
    assert_eq!(
        reordered.flatten_all()?.to_vec1::<u32>()?,
        [0, 2, 1, 3, 4, 6, 5, 7]
    );
    Ok(())
}

#[test]
#[ignore = "needs the real model files"]
fn clip_codes_match_official() {
    let speech_tokenizer = base_model_dir().join("speech_tokenizer");
    let mut encoder = ClipCodeEncoder::load(&speech_tokenizer, &Device::Cpu).unwrap();

    let man_samples = fixture_samples("Man01");
    let man_codes = encoder.encode(&man_samples).unwrap();
    compare_fixture_codes(&man_codes, "Man01", "0.6b_prompt", "icl_ref_codes");
    compare_fixture_codes(&man_codes, "Man01", "0.6b", "icl_codes");

    for clip in ["Woman11", "Girl04"] {
        let codes = encoder.encode(&fixture_samples(clip)).unwrap();
        compare_fixture_codes(&codes, clip, "0.6b", "icl_codes");
    }
}
