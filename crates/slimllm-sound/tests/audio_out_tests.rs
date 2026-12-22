use std::time::Duration;

use slimllm_sound::{AudioOut, CpalOut};

#[test]
#[ignore = "requires an available output device"]
fn cpal_output_plays_a_tone_without_returning_an_error() {
    let output = CpalOut::new("").expect("this PC should have an output device");
    let sample_rate = 44_100;
    let samples: Vec<f32> = (0..sample_rate)
        .map(|index| {
            (std::f32::consts::TAU * 440.0 * index as f32 / sample_rate as f32).sin() * 0.25
        })
        .collect();

    assert!(output.play(&samples, sample_rate).is_ok());
    while output.is_playing() {
        std::thread::sleep(Duration::from_millis(10));
    }
}
