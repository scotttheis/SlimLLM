use std::path::{Path, PathBuf};

use any_tts::{DType, DeviceSelection, ModelType, TtsConfig, TtsModel};
use candle_core::{Device, Tensor};
use safetensors::tensor::{Dtype, SafeTensors, TensorView};

use super::{CodeGenOptions, Qwen3TtsModel, build_icl_prompt, build_xvec_prompt};
use crate::engines::qwen_clone::{
    CloneMode, IclPrompt, codec_encoder::ClipCodeEncoder, make_clone_prompt, speak_cloned,
    speaker_encoder::SpeakerEncoder,
};

const PROMPT_TEXT: &str = "The old lighthouse keeper climbed the stairs.";
const REFERENCE_TEXT: &str = "The birch canoe slid on the smooth planks. A cold breeze blew across the quiet lake. The quick brown fox jumps over the lazy dog.";
const SPOKEN_TEXT: &str =
    "The old lighthouse keeper climbed the stairs slowly, counting every step.";

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clone")
}

fn model_dir() -> PathBuf {
    std::env::var_os("SLIMLLM_QWEN_BASE_06B")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:/Models/Audio/Qwen3-TTS-0.6B-Base"))
}

fn model_dir_17b() -> PathBuf {
    std::env::var_os("SLIMLLM_QWEN_BASE_17B")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:/Models/Audio/Qwen3-TTS-1.7B-Base"))
}

fn load_model(device: DeviceSelection, dtype: DType) -> Qwen3TtsModel {
    load_model_from(&model_dir(), device, dtype)
}

fn load_model_from(path: &Path, device: DeviceSelection, dtype: DType) -> Qwen3TtsModel {
    let config = TtsConfig::new(ModelType::Qwen3Tts)
        .with_model_path(path.display().to_string())
        .with_device(device)
        .with_dtype(dtype);
    Qwen3TtsModel::load(config).unwrap()
}

fn load_fixture() -> Vec<u8> {
    std::fs::read(fixture_dir().join("Man01_0.6b_prompt.safetensors")).unwrap()
}

fn f32_values(tensor: &TensorView<'_>) -> Vec<f32> {
    assert_eq!(tensor.dtype(), Dtype::F32);
    tensor
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|bytes| f32::from_le_bytes(*bytes))
        .collect()
}

fn u32_values(tensor: &TensorView<'_>) -> Vec<u32> {
    match tensor.dtype() {
        Dtype::I64 => tensor
            .data()
            .as_chunks::<8>()
            .0
            .iter()
            .map(|bytes| u32::try_from(i64::from_le_bytes(*bytes)).unwrap())
            .collect(),
        Dtype::U32 => tensor
            .data()
            .as_chunks::<4>()
            .0
            .iter()
            .map(|bytes| u32::from_le_bytes(*bytes))
            .collect(),
        dtype => panic!("expected integer codec IDs, got {dtype:?}"),
    }
}

fn compare_tensor(name: &str, actual: &Tensor, expected: &TensorView<'_>) -> f32 {
    let expected_values = f32_values(expected);
    let actual_values = actual.flatten_all().unwrap().to_vec1::<f32>().unwrap();
    assert_eq!(actual_values.len(), expected_values.len(), "{name} length");
    let max_abs = actual_values
        .iter()
        .zip(expected_values)
        .map(|(actual, expected)| (actual - expected).abs())
        .fold(0.0_f32, f32::max);
    println!("{name}: max absolute error = {max_abs:.9}");
    assert!(max_abs < 1e-4, "{name}: max absolute error {max_abs}");
    max_abs
}

fn tensor_3d(view: &TensorView<'_>, device: &Device) -> Tensor {
    let shape = view.shape();
    assert_eq!(shape.len(), 2);
    Tensor::from_vec(f32_values(view), (1, shape[0], shape[1]), device).unwrap()
}

fn expected_codes(view: &TensorView<'_>) -> Vec<[u32; 16]> {
    assert_eq!(view.shape().len(), 2);
    assert_eq!(view.shape()[1], 16);
    u32_values(view)
        .as_chunks::<16>()
        .0
        .iter()
        .map(|row| {
            let mut frame = [0_u32; 16];
            frame.copy_from_slice(row);
            frame
        })
        .collect()
}

fn assert_first_twelve(actual: &[[u32; 16]], expected: &[[u32; 16]], label: &str) {
    assert!(actual.len() >= 12, "{label}: only {} frames", actual.len());
    assert!(expected.len() >= 12, "{label}: fixture is too short");
    assert_eq!(&actual[..12], &expected[..12], "{label} first 12 frames");
}

#[test]
#[ignore = "needs the real model files"]
fn xvec_prompt_matches_official() {
    let model = load_model(DeviceSelection::Cpu, DType::F32);
    let bytes = load_fixture();
    let fixture = SafeTensors::deserialize(&bytes).unwrap();
    let speaker = f32_values(&fixture.tensor("xvec_speaker").unwrap());
    let rows = build_xvec_prompt(&model, &speaker, PROMPT_TEXT, "English").unwrap();
    let prefill = fixture.tensor("xvec_prefill").unwrap();
    let trailing = fixture.tensor("xvec_trailing").unwrap();
    let pad = fixture.tensor("tts_pad").unwrap();
    assert_eq!(rows.prefill.dims(), [1, 10, model.hidden_size()]);
    assert_eq!(rows.trailing.dims(), [1, 9, model.hidden_size()]);
    assert_eq!(rows.tts_pad.dims(), [model.hidden_size()]);
    compare_tensor("xvec prefill", &rows.prefill, &prefill);
    compare_tensor("xvec trailing", &rows.trailing, &trailing);
    compare_tensor("tts pad", &rows.tts_pad, &pad);
}

#[test]
#[ignore = "needs the real model files"]
fn xvec_greedy_codes_match_official() {
    let model = load_model(DeviceSelection::Cpu, DType::F32);
    let bytes = load_fixture();
    let fixture = SafeTensors::deserialize(&bytes).unwrap();
    let expected = expected_codes(&fixture.tensor("xvec_greedy_codes").unwrap());
    let options = CodeGenOptions {
        max_tokens: 12,
        temperature: 0.0,
        top_k: 50,
        sub_temperature: 0.0,
        sub_top_k: 50,
        sub_top_p: 1.0,
    };

    let prefill = tensor_3d(&fixture.tensor("xvec_prefill").unwrap(), model.device());
    let trailing = tensor_3d(&fixture.tensor("xvec_trailing").unwrap(), model.device());
    let pad = Tensor::from_vec(
        f32_values(&fixture.tensor("tts_pad").unwrap()),
        (model.hidden_size(),),
        model.device(),
    )
    .unwrap();
    let fixture_prompt_codes = model
        .generate_codes_from_prompt(&prefill, &trailing, &pad, &options)
        .unwrap();
    assert_first_twelve(&fixture_prompt_codes, &expected, "fixture prompt");

    let speaker = f32_values(&fixture.tensor("xvec_speaker").unwrap());
    let rows = build_xvec_prompt(&model, &speaker, PROMPT_TEXT, "English").unwrap();
    let assembled_prompt_codes = model
        .generate_codes_from_prompt(&rows.prefill, &rows.trailing, &rows.tts_pad, &options)
        .unwrap();
    assert_first_twelve(
        &assembled_prompt_codes,
        &expected,
        "assembled x-vector prompt",
    );
}

#[test]
#[ignore = "needs the real model files"]
fn icl_prompt_matches_official() {
    let model = load_model(DeviceSelection::Cpu, DType::F32);
    let bytes = load_fixture();
    let fixture = SafeTensors::deserialize(&bytes).unwrap();
    let speaker = f32_values(&fixture.tensor("icl_speaker").unwrap());
    let icl = IclPrompt {
        codes: expected_codes(&fixture.tensor("icl_ref_codes").unwrap()),
        ref_text: REFERENCE_TEXT.to_owned(),
    };
    let rows = build_icl_prompt(&model, &speaker, PROMPT_TEXT, "English", &icl).unwrap();
    assert_eq!(rows.prefill.dims(), [1, 102, model.hidden_size()]);
    assert_eq!(rows.trailing.dims(), [1, 1, model.hidden_size()]);
    assert_eq!(rows.tts_pad.dims(), [model.hidden_size()]);
    compare_tensor(
        "ICL prefill",
        &rows.prefill,
        &fixture.tensor("icl_prefill").unwrap(),
    );
    compare_tensor(
        "ICL trailing",
        &rows.trailing,
        &fixture.tensor("icl_trailing").unwrap(),
    );
    compare_tensor(
        "ICL tts pad",
        &rows.tts_pad,
        &fixture.tensor("tts_pad").unwrap(),
    );
}

#[test]
#[ignore = "needs the real model files"]
fn icl_greedy_codes_match_official() {
    let model = load_model(DeviceSelection::Cpu, DType::F32);
    let bytes = load_fixture();
    let fixture = SafeTensors::deserialize(&bytes).unwrap();
    let expected = expected_codes(&fixture.tensor("icl_greedy_codes").unwrap());
    let speaker = f32_values(&fixture.tensor("icl_speaker").unwrap());
    let icl = IclPrompt {
        codes: expected_codes(&fixture.tensor("icl_ref_codes").unwrap()),
        ref_text: REFERENCE_TEXT.to_owned(),
    };
    let rows = build_icl_prompt(&model, &speaker, PROMPT_TEXT, "English", &icl).unwrap();
    let options = CodeGenOptions {
        max_tokens: 12,
        temperature: 0.0,
        top_k: 50,
        sub_temperature: 0.0,
        sub_top_k: 50,
        sub_top_p: 1.0,
    };
    let actual = model
        .generate_codes_from_prompt(&rows.prefill, &rows.trailing, &rows.tts_pad, &options)
        .unwrap();
    assert_first_twelve(&actual, &expected, "ICL prompt");
}

#[test]
#[ignore = "needs the real model files"]
fn xvec_speaks_requested_line_06b() {
    let model = load_model(DeviceSelection::Cuda(0), DType::BF16);
    let device = Device::new_cuda(0).unwrap();
    let encoder = SpeakerEncoder::load(&model_dir(), &device).unwrap();
    let bytes = std::fs::read(fixture_dir().join("Man01_mel.safetensors")).unwrap();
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
    let prompt = make_clone_prompt(
        &encoder,
        None,
        &samples,
        24_000,
        CloneMode::XVector,
        "Man01",
        None,
    )
    .unwrap();
    assert!(prompt.icl.is_none());
    let options = CodeGenOptions {
        max_tokens: 512,
        ..CodeGenOptions::default()
    };
    let audio = speak_cloned(&model, &prompt, SPOKEN_TEXT, "English", &options).unwrap();
    assert!(
        audio.len() > 24_000,
        "expected a spoken line, got {} samples",
        audio.len()
    );
    assert!(audio.iter().all(|sample| sample.is_finite()));
    assert!(audio.iter().any(|sample| sample.abs() > 1e-4));
    let output_dir = Path::new(r"C:\tmp\SlimLLM\clone-17.5");
    std::fs::create_dir_all(output_dir).unwrap();
    let output = output_dir.join("Man01_06b_xvec.wav");
    crate::wavio::write_wav(&output, 24_000, &audio).unwrap();
    assert!(output.is_file());
}

#[test]
#[ignore = "needs the real model files"]
fn icl_speaks_requested_line_06b_and_17b() {
    let fixture_bytes = std::fs::read(fixture_dir().join("Man01_mel.safetensors")).unwrap();
    let fixture = SafeTensors::deserialize(&fixture_bytes).unwrap();
    let pcm = fixture.tensor("pcm16").unwrap();
    assert_eq!(pcm.dtype(), Dtype::I16);
    let samples: Vec<f32> = pcm
        .data()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| f32::from(i16::from_le_bytes([pair[0], pair[1]])) / 32768.0)
        .collect();

    let output_dir = Path::new(r"C:\tmp\SlimLLM\clone-17.5");
    std::fs::create_dir_all(output_dir).unwrap();
    for (size, model_path) in [("06b", model_dir()), ("17b", model_dir_17b())] {
        let model = load_model_from(&model_path, DeviceSelection::Cuda(0), DType::BF16);
        let device = Device::new_cuda(0).unwrap();
        let speaker_encoder = SpeakerEncoder::load(&model_path, &device).unwrap();
        let mut clip_code_encoder =
            ClipCodeEncoder::load(&model_path.join("speech_tokenizer"), &device).unwrap();
        let prompt = make_clone_prompt(
            &speaker_encoder,
            Some(&mut clip_code_encoder),
            &samples,
            24_000,
            CloneMode::Icl,
            "Man01",
            Some(REFERENCE_TEXT),
        )
        .unwrap();
        assert!(prompt.icl.is_some());
        let options = CodeGenOptions {
            max_tokens: 512,
            ..CodeGenOptions::default()
        };
        let audio = speak_cloned(&model, &prompt, SPOKEN_TEXT, "English", &options).unwrap();
        assert!(audio.len() > 24_000, "{size}: expected a spoken line");
        assert!(audio.iter().all(|sample| sample.is_finite()));
        assert!(audio.iter().any(|sample| sample.abs() > 1e-4));
        let output = output_dir.join(format!("Man01_{size}_icl.wav"));
        crate::wavio::write_wav(&output, 24_000, &audio).unwrap();
        assert!(output.is_file(), "{size}: output file was not written");
    }
}
