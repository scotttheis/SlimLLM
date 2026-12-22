use candle_core::{DType, Device, Tensor};
use candle_nn::Linear;

use super::{AdaptiveRmsNorm, RotaryTable, SkipAction, apply_rotary, uvit_skip_action};

#[test]
fn adaptive_rms_norm_applies_projected_scale_and_bias() {
    let device = Device::Cpu;
    let norm_weight = Tensor::ones(2, DType::F32, &device).unwrap();
    let project_weight = Tensor::zeros((4, 2), DType::F32, &device).unwrap();
    let project_bias = Tensor::from_vec(vec![2.0_f32, 3.0, 0.5, -1.0], 4, &device).unwrap();
    let norm = AdaptiveRmsNorm {
        norm_weight,
        project_layer: Linear::new(project_weight, Some(project_bias)),
        width: 2,
        eps: 1e-5,
    };
    let input = Tensor::from_vec(vec![3.0_f32, 4.0, 0.0, 2.0], (1, 2, 2), &device).unwrap();
    let condition = Tensor::zeros((1, 1, 2), DType::F32, &device).unwrap();

    let actual = norm.forward(&input, &condition).unwrap();
    let actual = actual.flatten_all().unwrap().to_vec1::<f32>().unwrap();
    let expected = [2.197_055_f32, 2.394_112, 0.5, 3.242_638];
    for (actual, expected) in actual.iter().zip(expected) {
        assert!((*actual - expected).abs() < 1e-4, "{actual} != {expected}");
    }
}

#[test]
fn rotary_positions_rotate_interleaved_pairs_from_position_zero() {
    let device = Device::Cpu;
    let rotary = RotaryTable::new(2, 4, 10_000.0, &device).unwrap();
    let input = Tensor::from_vec(
        vec![1.0_f32, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0],
        (1, 2, 1, 4),
        &device,
    )
    .unwrap();

    let actual = apply_rotary(&input, &rotary)
        .unwrap()
        .flatten_all()
        .unwrap()
        .to_vec1::<f32>()
        .unwrap();
    let expected = [
        1.0_f32,
        0.0,
        1.0,
        0.0,
        1.0_f32.cos(),
        1.0_f32.sin(),
        0.01_f32.cos(),
        0.01_f32.sin(),
    ];
    for (actual, expected) in actual.iter().zip(expected) {
        assert!((*actual - expected).abs() < 1e-6, "{actual} != {expected}");
    }
}

#[test]
fn uvit_skip_schedule_emits_then_receives_in_reverse_order() {
    let expected_actions = [
        SkipAction::Emit,
        SkipAction::Emit,
        SkipAction::Emit,
        SkipAction::Emit,
        SkipAction::Emit,
        SkipAction::Emit,
        SkipAction::None,
        SkipAction::Receive,
        SkipAction::Receive,
        SkipAction::Receive,
        SkipAction::Receive,
        SkipAction::Receive,
        SkipAction::Receive,
    ];
    let actual_actions = (0..13)
        .map(|index| uvit_skip_action(index, 13))
        .collect::<Vec<_>>();
    assert_eq!(actual_actions, expected_actions);

    let device = Device::Cpu;
    let mut stack = Vec::new();
    let mut received = Vec::new();
    for index in 0..13 {
        match uvit_skip_action(index, 13) {
            SkipAction::Emit => {
                stack.push(Tensor::from_vec(vec![index as f32], 1, &device).unwrap())
            }
            SkipAction::Receive => {
                received.push(stack.pop().unwrap().to_vec1::<f32>().unwrap()[0] as usize)
            }
            SkipAction::None => {}
        }
    }
    assert_eq!(received, [5, 4, 3, 2, 1, 0]);
    assert!(stack.is_empty());
}
