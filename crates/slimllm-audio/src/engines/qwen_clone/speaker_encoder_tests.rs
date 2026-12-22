use candle_core::{Device, Tensor};
use candle_nn::{Conv1d, Conv1dConfig};

use super::{Res2Net, SameConv, Tdnn, reflect_pad_time};

#[test]
fn reflect_padding_excludes_edges_and_preserves_channels() {
    let x = Tensor::from_vec(
        vec![1_f32, 2., 3., 4., 10., 20., 30., 40.],
        (1, 2, 4),
        &Device::Cpu,
    )
    .unwrap();
    let y = reflect_pad_time(&x, 1, 2).unwrap();
    assert_eq!(y.dims(), [1, 2, 7]);
    assert_eq!(
        y.flatten_all().unwrap().to_vec1::<f32>().unwrap(),
        [
            2., 1., 2., 3., 4., 3., 2., 20., 10., 20., 30., 40., 30., 20.
        ]
    );
    assert_eq!(
        reflect_pad_time(&x, 0, 0)
            .unwrap()
            .flatten_all()
            .unwrap()
            .to_vec1::<f32>()
            .unwrap(),
        [1., 2., 3., 4., 10., 20., 30., 40.]
    );
}

#[test]
fn reflect_padding_rejects_padding_at_least_time_length() {
    let x = Tensor::zeros((1, 2, 4), candle_core::DType::F32, &Device::Cpu).unwrap();
    assert!(reflect_pad_time(&x, 4, 0).is_err());
    assert!(reflect_pad_time(&x, 0, 4).is_err());
}

#[test]
fn res2net_starts_recurrence_at_second_processed_chunk() {
    let blocks = (0..7)
        .map(|_| {
            let weight = Tensor::from_vec(vec![2.0_f32], (1, 1, 1), &Device::Cpu).unwrap();
            Tdnn(SameConv(Conv1d::new(weight, None, Conv1dConfig::default())))
        })
        .collect();
    let x = Tensor::from_vec(
        vec![10_f32, -2., 3., 4., -5., 6., 7., 8.],
        (1, 8, 1),
        &Device::Cpu,
    )
    .unwrap();
    let y = Res2Net { blocks }.forward(&x).unwrap();
    assert_eq!(y.dims(), [1, 8, 1]);
    assert_eq!(
        y.flatten_all().unwrap().to_vec1::<f32>().unwrap(),
        [10., 0., 6., 20., 30., 72., 158., 332.]
    );
}
