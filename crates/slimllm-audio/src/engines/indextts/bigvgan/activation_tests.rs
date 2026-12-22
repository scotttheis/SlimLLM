use candle_core::{Device, Tensor};

use super::{DownSample1d, SnakeBeta, UpSample1d, replicate_pad_1d};

#[test]
fn snakebeta_uses_log_scaled_alpha_and_beta() {
    let device = Device::Cpu;
    let input = Tensor::from_vec(vec![std::f32::consts::FRAC_PI_4], (1, 1, 1), &device).unwrap();
    let alpha = Tensor::from_vec(vec![2.0_f32.ln()], 1, &device).unwrap();
    let beta = Tensor::from_vec(vec![4.0_f32.ln()], 1, &device).unwrap();
    let activation = SnakeBeta::new(alpha, beta, true);

    let actual = activation
        .forward(&input)
        .unwrap()
        .flatten_all()
        .unwrap()
        .to_vec1::<f32>()
        .unwrap();

    assert!((actual[0] - (std::f32::consts::FRAC_PI_4 + 0.25)).abs() < 1e-6);
}

#[test]
fn anti_alias_padding_repeats_the_edge_samples() {
    let device = Device::Cpu;
    let input = Tensor::from_vec(vec![2.0_f32, -3.0], (1, 1, 2), &device).unwrap();

    let actual = replicate_pad_1d(&input, 2, 1)
        .unwrap()
        .flatten_all()
        .unwrap()
        .to_vec1::<f32>()
        .unwrap();

    assert_eq!(actual, [2.0, 2.0, 2.0, -3.0, -3.0]);
}

#[test]
fn anti_alias_downsample_applies_its_filter_after_replicate_padding() {
    let device = Device::Cpu;
    let input = Tensor::from_vec(
        vec![2.0_f32, 6.0, 10.0, 14.0, -2.0, 0.0, 2.0, 4.0],
        (1, 2, 4),
        &device,
    )
    .unwrap();
    let filter = Tensor::from_vec(vec![0.25_f32, 0.5, 0.25], (1, 1, 3), &device).unwrap();
    let downsample = DownSample1d { filter, stride: 2 };

    let actual = downsample
        .forward(&input)
        .unwrap()
        .flatten_all()
        .unwrap()
        .to_vec1::<f32>()
        .unwrap();

    assert_eq!(actual, [3.0, 10.0, -1.5, 2.0]);
}

#[test]
fn anti_alias_upsample_preserves_a_constant_signal() {
    let device = Device::Cpu;
    let input = Tensor::ones((1, 3, 3), candle_core::DType::F32, &device).unwrap();
    let filter = Tensor::from_vec(vec![1.0_f32 / 12.0; 12], (1, 1, 12), &device).unwrap();
    let upsample = UpSample1d { filter };

    let actual = upsample
        .forward(&input)
        .unwrap()
        .flatten_all()
        .unwrap()
        .to_vec1::<f32>()
        .unwrap();

    assert_eq!(actual.len(), 18);
    assert!(actual.iter().all(|sample| (*sample - 1.0).abs() < 1e-6));
}
