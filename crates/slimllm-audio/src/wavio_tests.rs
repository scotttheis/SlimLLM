use super::*;

#[test]
fn write_then_read_keeps_rate_and_shape() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.wav");
    let samples: Vec<f32> = (0..2400).map(|n| (n as f32 * 0.05).sin() * 0.5).collect();
    write_wav(&path, 24_000, &samples).unwrap();
    let (back, rate) = read_wav(&path).unwrap();
    assert_eq!(rate, 24_000);
    assert_eq!(back.len(), samples.len());
    let worst = samples
        .iter()
        .zip(&back)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max);
    assert!(worst < 1e-3, "16-bit rounding only, got {worst}");
}

#[test]
fn loud_samples_are_clamped() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("loud.wav");
    write_wav(&path, 8_000, &[3.0, -3.0]).unwrap();
    let (back, _) = read_wav(&path).unwrap();
    assert!(back[0] > 0.99 && back[1] < -0.99);
}

#[test]
fn stereo_is_mixed_to_mono() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("st.wav");
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: 8_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(&path, spec).unwrap();
    for _ in 0..10 {
        writer.write_sample(16_384i16).unwrap();
        writer.write_sample(0i16).unwrap();
    }
    writer.finalize().unwrap();
    let (mono, _) = read_wav(&path).unwrap();
    assert_eq!(mono.len(), 10);
    assert!((mono[0] - 0.25).abs() < 1e-3);
}

#[test]
fn a_missing_file_is_an_error_with_the_path() {
    let error = read_wav(Path::new("no-such.wav")).unwrap_err().to_string();
    assert!(error.contains("no-such.wav"), "{error}");
}
