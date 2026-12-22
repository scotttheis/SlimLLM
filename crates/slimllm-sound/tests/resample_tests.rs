use slimllm_sound::resample::resample_mono;

fn sine(sample_rate: u32, seconds: f32, frequency: f32) -> Vec<f32> {
    let count = (sample_rate as f32 * seconds) as usize;
    (0..count)
        .map(|index| (std::f32::consts::TAU * frequency * index as f32 / sample_rate as f32).sin())
        .collect()
}

fn estimate_frequency(samples: &[f32], sample_rate: u32) -> f32 {
    let start = samples.len() / 10;
    let end = samples.len() * 9 / 10;
    let crossings = samples[start..end]
        .windows(2)
        .filter(|pair| pair[0] <= 0.0 && pair[1] > 0.0)
        .count();
    crossings as f32 * sample_rate as f32 / (end - start) as f32
}

#[test]
fn resamples_sine_with_correct_length_and_frequency_at_common_device_rates() {
    let input_rate = 24_000;
    let input = sine(input_rate, 1.0, 440.0);

    for output_rate in [48_000, 44_100] {
        let output = resample_mono(&input, input_rate, output_rate)
            .expect("the sample-rate conversion should succeed");
        let exact_len = input.len() as f64 * output_rate as f64 / input_rate as f64;
        let length_error = (output.len() as f64 - exact_len).abs() / exact_len;
        assert!(length_error <= 0.01, "length error was {length_error}");

        let frequency = estimate_frequency(&output, output_rate);
        assert!(
            (frequency - 440.0).abs() <= 4.4,
            "frequency was {frequency}"
        );
    }
}

#[test]
fn resampler_returns_empty_and_passes_through_equal_rates() {
    assert!(
        resample_mono(&[], 24_000, 48_000)
            .expect("empty audio should resample")
            .is_empty()
    );

    let input = vec![0.0, -0.25, 0.5, 1.0];
    assert_eq!(
        resample_mono(&input, 24_000, 24_000).expect("equal rates should pass through"),
        input
    );
}

#[test]
fn resampler_rejects_zero_sample_rates() {
    assert!(resample_mono(&[0.0], 0, 48_000).is_err());
    assert!(resample_mono(&[0.0], 24_000, 0).is_err());
}
