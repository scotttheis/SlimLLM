use candle_core::{Device, Tensor};

use super::Paths;
use super::audio_in::prepare_audio;
use super::conditioning::{ClipConditioning, ConditioningModels};
use super::fbank::seamless_m4t_features;
use super::real_parity_tests::{CLIPS, GoldenClip, cpu_and_gpu, matching_s_ref_max, tensor_error};
use super::s2mel::length_regulator::LengthRegulator;

#[test]
#[ignore = "needs the IndexTTS-2 files"]
fn indextts_resample_matches_real_clip_audio_rates() {
    let paths = Paths::from_env();
    for clip_name in CLIPS {
        let clip = GoldenClip::load(&paths, clip_name);
        let audio_22k = clip.f32_values("audio_22k");
        let expected_16k = clip.f32_values("audio_16k");
        let actual = prepare_audio(&audio_22k, 22_050).unwrap();
        assert_eq!(actual.audio_16k.len(), expected_16k.len(), "{clip_name}");
        let error = max_abs_values(&actual.audio_16k, &expected_16k);
        println!("{clip_name} 22050->16000 max abs = {error:.9}");
        assert!(error < 1e-5, "{clip_name}: max abs error {error}");
    }
}

#[test]
#[ignore = "needs the IndexTTS-2 files"]
fn indextts_seamless_features_match_real_clip_goldens() {
    let paths = Paths::from_env();
    for clip_name in CLIPS {
        let clip = GoldenClip::load(&paths, clip_name);
        let audio_16k = clip.f32_values("audio_16k");
        let actual = seamless_m4t_features(&audio_16k).unwrap().input_features;
        let expected = clip.tensor("input_features", &Device::Cpu);
        let (max_error, mean_error) = tensor_error(&actual, &expected);
        println!("{clip_name} SeamlessM4T features: max {max_error:.8}, mean {mean_error:.8}");
        assert!(max_error < 1e-3, "{clip_name}: max error {max_error}");
        let audio_22k = clip.f32_values("audio_22k");
        let prepared = prepare_audio(&audio_22k, 22_050).unwrap();
        let resampled = seamless_m4t_features(&prepared.audio_16k)
            .unwrap()
            .input_features;
        let (resampled_max, resampled_mean) = tensor_error(&resampled, &expected);
        println!(
            "{clip_name} resampled SeamlessM4T features: max {resampled_max:.8}, mean {resampled_mean:.8}"
        );
    }
}

#[test]
#[ignore = "needs the IndexTTS-2 files"]
fn indextts_prompt_condition_matches_clip_on_cpu_and_gpu() {
    let paths = Paths::from_env();
    for (device_name, device) in cpu_and_gpu() {
        let model = LengthRegulator::load(&paths, &device).unwrap();
        for clip_name in CLIPS {
            let clip = GoldenClip::load(&paths, clip_name);
            let s_ref = clip.tensor("s_ref", &device);
            let ref_mel = clip.tensor("ref_mel", &device);
            let mel_frames = ref_mel.dim(2).unwrap();
            let actual = model.forward(&s_ref, mel_frames).unwrap();
            let expected = clip.tensor("prompt_condition", &device);
            let (max_error, mean_error) = tensor_error(&actual, &expected);
            println!(
                "{clip_name} {device_name} prompt_condition: max {max_error:.8}, mean {mean_error:.8}"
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
fn indextts_clip_conditioning_matches_all_clip_tensors_on_cpu_and_gpu() {
    let paths = Paths::from_env();
    let mut parity_errors = Vec::new();
    for (device_name, device) in cpu_and_gpu() {
        let models = ConditioningModels::load(&paths, &device).unwrap();
        for clip_name in CLIPS {
            let clip = GoldenClip::load(&paths, clip_name);
            let audio_22k = clip.f32_values("audio_22k");
            let actual = ClipConditioning::compute(&audio_22k, 22_050, &models).unwrap();
            let expected_input_features = clip.tensor("input_features", &device);
            let (input_max, input_mean) =
                tensor_error(&actual.input_features, &expected_input_features);
            println!(
                "{clip_name} {device_name} input_features: max {input_max:.8}, mean {input_mean:.8}"
            );
            record_tensor_error(
                &mut parity_errors,
                &clip,
                device_name,
                "spk_cond_emb",
                &actual.spk_cond_emb,
                5e-2,
            );
            record_tensor_error(
                &mut parity_errors,
                &clip,
                device_name,
                "ref_mel",
                &actual.ref_mel,
                1e-3,
            );
            let expected_ids = clip.i64_values("codec_indices");
            let actual_ids = actual
                .codec_indices
                .to_device(&Device::Cpu)
                .unwrap()
                .flatten_all()
                .unwrap()
                .to_vec1::<u32>()
                .unwrap();
            let equal = actual_ids
                .iter()
                .zip(&expected_ids)
                .filter(|(actual, expected)| i64::from(**actual) == **expected)
                .count();
            let rate = equal as f64 / expected_ids.len() as f64;
            println!("{clip_name} {device_name} end-to-end codec indices = {rate:.5}");
            if actual_ids.len() != expected_ids.len() || rate < 0.99 {
                parity_errors.push(format!(
                    "{clip_name} {device_name}: {rate:.5} codec indices"
                ));
            }
            let expected_prompt = clip.tensor("prompt_condition", &device);
            let (prompt_max, prompt_mean) =
                tensor_error(&actual.prompt_condition, &expected_prompt);
            println!(
                "{clip_name} {device_name} prompt_condition: max {prompt_max:.8}, mean {prompt_mean:.8}"
            );
            if rate == 1.0 && prompt_max >= 1e-3 {
                parity_errors.push(format!(
                    "{clip_name} {device_name} prompt_condition max {prompt_max}"
                ));
            }
            let expected_s_ref = clip.tensor("s_ref", &device);
            if actual.s_ref.dims() == expected_s_ref.dims()
                && actual_ids.len() == expected_ids.len()
            {
                let matched_s_ref_error =
                    matching_s_ref_max(&actual.s_ref, &expected_s_ref, &actual_ids, &expected_ids);
                let full_s_ref_error = tensor_error(&actual.s_ref, &expected_s_ref).0;
                println!(
                    "{clip_name} {device_name} end-to-end S_ref: matched max {matched_s_ref_error:.8}, full max {full_s_ref_error:.8}"
                );
                if matched_s_ref_error >= 1e-3 {
                    parity_errors.push(format!(
                        "{clip_name} {device_name}: matched S_ref max {matched_s_ref_error}"
                    ));
                }
            } else {
                parity_errors.push(format!("{clip_name} {device_name}: S_ref shape mismatch"));
            }
            let expected_style = clip.tensor("style", &device);
            let style_cosine =
                super::real_parity_tests::cosine_similarity(&actual.style, &expected_style);
            println!("{clip_name} {device_name} end-to-end style cosine = {style_cosine:.10}");
            if style_cosine < 0.9999 {
                parity_errors.push(format!(
                    "{clip_name} {device_name}: CAMPPlus cosine {style_cosine}"
                ));
            }
        }
    }
    assert!(
        parity_errors.is_empty(),
        "end-to-end conditioning parity: {parity_errors:?}"
    );
}

fn record_tensor_error(
    parity_errors: &mut Vec<String>,
    clip: &GoldenClip,
    device_name: &str,
    name: &str,
    actual: &Tensor,
    tolerance: f32,
) {
    let expected = clip.tensor(name, actual.device());
    let (max_error, mean_error) = tensor_error(actual, &expected);
    println!(
        "{} {} {}: max {max_error:.8}, mean {mean_error:.8}",
        clip.name, device_name, name
    );
    if max_error >= tolerance {
        parity_errors.push(format!(
            "{} {device_name} {name}: max {max_error}",
            clip.name
        ));
    }
}

fn max_abs_values(actual: &[f32], expected: &[f32]) -> f32 {
    assert_eq!(actual.len(), expected.len());
    actual
        .iter()
        .zip(expected)
        .map(|(actual, expected)| (actual - expected).abs())
        .fold(0.0, f32::max)
}
