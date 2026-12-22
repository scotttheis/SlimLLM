use std::thread;
use std::time::Duration;

use slimllm_sound::{AudioOut, CpalOut};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let output = CpalOut::new("")?;
    let sample_rate = 44_100_u32;
    let samples: Vec<f32> = (0..sample_rate)
        .map(|index| {
            (std::f32::consts::TAU * 440.0 * index as f32 / sample_rate as f32).sin() * 0.25
        })
        .collect();
    output.play(&samples, sample_rate)?;
    while output.is_playing() {
        thread::sleep(Duration::from_millis(10));
    }
    Ok(())
}
