use std::path::Path;

use candle_core::{Device, Tensor};
use safetensors::{Dtype, SafeTensors};

use super::BigVgan;
use crate::engines::indextts::Paths;
use crate::engines::indextts::real_parity_tests::tensor_error;

const CLIPS: [&str; 2] = ["Man01", "Woman11"];

#[test]
#[ignore = "needs the IndexTTS-2 model files, BigVGAN goldens and CUDA"]
fn bigvgan_matches_official() {
    let paths = Paths::from_env();
    let device = Device::new_cuda(0).expect("BigVGAN parity requires CUDA device 0");
    let model = BigVgan::load(&paths, &device).expect("load converted BigVGAN weights");
    let mut parity_errors = Vec::new();

    for clip_name in CLIPS {
        let mel = read_f32_tensor(&paths.golden_s2mel(clip_name), "mel", &device);
        let golden_path = paths
            .golden_dir
            .join(format!("bigvgan_{clip_name}.safetensors"));
        let expected = read_f32_tensor(&golden_path, "wav", &device);
        let actual = model.forward(&mel).expect("run BigVGAN on golden mel");
        assert_eq!(actual.dims(), [1, 1, mel.dim(2).unwrap() * 256]);
        let (max_error, mean_error) = tensor_error(&actual, &expected);
        assert_eq!(actual.dims(), expected.dims(), "{clip_name} waveform shape");
        print_error_regions(&actual, &expected, clip_name);
        println!("{clip_name} BigVGAN F32 max abs {max_error:.9}, mean abs {mean_error:.9}");
        if max_error >= 1e-3 {
            parity_errors.push(format!(
                "{clip_name}: max abs {max_error}, mean abs {mean_error}"
            ));
        }
    }
    assert!(
        parity_errors.is_empty(),
        "BigVGAN audio parity: {parity_errors:?}"
    );
}

fn read_f32_tensor(path: &Path, name: &str, device: &Device) -> Tensor {
    let bytes = std::fs::read(path).expect("read BigVGAN golden");
    let tensors = SafeTensors::deserialize(&bytes).expect("decode BigVGAN golden");
    let view = tensors.tensor(name).expect("find BigVGAN golden tensor");
    assert_eq!(view.dtype(), Dtype::F32, "{name} is not F32");
    let values = view
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|bytes| f32::from_le_bytes(*bytes))
        .collect::<Vec<_>>();
    Tensor::from_vec(values, view.shape().to_vec(), device).expect("create BigVGAN golden tensor")
}

fn print_error_regions(actual: &Tensor, expected: &Tensor, clip_name: &str) {
    let actual = actual
        .to_device(&Device::Cpu)
        .unwrap()
        .flatten_all()
        .unwrap()
        .to_vec1::<f32>()
        .unwrap();
    let expected = expected
        .to_device(&Device::Cpu)
        .unwrap()
        .flatten_all()
        .unwrap()
        .to_vec1::<f32>()
        .unwrap();
    let length = actual.len();
    let max_index = (0..length)
        .max_by(|&left, &right| {
            (actual[left] - expected[left])
                .abs()
                .total_cmp(&(actual[right] - expected[right]).abs())
        })
        .unwrap();
    println!(
        "{clip_name} BigVGAN global max at {max_index}: actual {:.9}, expected {:.9}",
        actual[max_index], expected[max_index]
    );
    let mut frame_errors = actual
        .chunks(256)
        .zip(expected.chunks(256))
        .enumerate()
        .map(|(frame, (actual, expected))| {
            let error = actual
                .iter()
                .zip(expected)
                .map(|(actual, expected)| (actual - expected).abs())
                .fold(0.0_f32, f32::max);
            (frame, error)
        })
        .collect::<Vec<_>>();
    frame_errors.sort_by(|left, right| right.1.total_cmp(&left.1));
    for (frame, error) in frame_errors.into_iter().take(12) {
        println!("{clip_name} BigVGAN frame {frame} max abs {error:.9}");
    }
    let context_start = max_index.saturating_sub(6);
    let context_end = (max_index + 7).min(length);
    for index in context_start..context_end {
        println!(
            "{clip_name} BigVGAN sample {index}: actual {:.9}, expected {:.9}, abs {:.9}",
            actual[index],
            expected[index],
            (actual[index] - expected[index]).abs()
        );
    }
    for (label, start, end) in [
        ("first", 0, 256.min(length)),
        ("middle", length / 2 - 128, (length / 2 + 128).min(length)),
        ("last", length.saturating_sub(256), length),
    ] {
        if start >= end {
            continue;
        }
        let (index, error) = (start..end)
            .map(|index| (index, (actual[index] - expected[index]).abs()))
            .max_by(|left, right| left.1.total_cmp(&right.1))
            .unwrap();
        println!(
            "{clip_name} BigVGAN {label} max abs {error:.9} at {index}: actual {:.9}, expected {:.9}",
            actual[index], expected[index]
        );
    }
}
