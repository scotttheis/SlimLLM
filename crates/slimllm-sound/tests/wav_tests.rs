use std::fs;

use slimllm_sound::wav::{WavInfo, read_wav, read_wav_info, write_wav};

#[test]
fn writes_and_reads_mono_pcm_within_one_16_bit_step() {
    let directory = tempfile::tempdir().expect("temporary directory should be available");
    let path = directory.path().join("round-trip.wav");
    let original = [-1.0, -0.75, -0.1, 0.0, 0.25, 0.9, 1.0];

    write_wav(&path, 24_000, &original).expect("WAV writing should succeed");
    let (decoded, rate) = read_wav(&path).expect("WAV reading should succeed");

    assert_eq!(rate, 24_000);
    assert_eq!(decoded.len(), original.len());
    for (actual, expected) in decoded.iter().zip(original) {
        assert!(
            (actual - expected).abs() <= 1.0 / 32_768.0 + f32::EPSILON,
            "decoded {actual} differed from {expected} by {}",
            (actual - expected).abs()
        );
    }
}

#[test]
fn reads_stereo_pcm_by_averaging_each_frame() {
    let directory = tempfile::tempdir().expect("temporary directory should be available");
    let path = directory.path().join("stereo.wav");
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: 48_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(&path, spec).expect("WAV writer should open");
    for sample in [-16_384_i16, 16_384, 8_192, 8_192] {
        writer
            .write_sample(sample)
            .expect("sample should be written");
    }
    writer.finalize().expect("WAV should be finalized");

    let (decoded, rate) = read_wav(&path).expect("stereo WAV should be read");

    assert_eq!(rate, 48_000);
    assert_eq!(decoded.len(), 2);
    assert!(decoded[0].abs() <= f32::EPSILON);
    assert!((decoded[1] - 0.25).abs() <= 1.0 / 32_768.0);
}

#[test]
fn reads_mono_32_bit_float_wav() {
    let directory = tempfile::tempdir().expect("temporary directory should be available");
    let path = directory.path().join("float.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 16_000,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&path, spec).expect("WAV writer should open");
    for sample in [-0.5_f32, 0.0, 0.75] {
        writer
            .write_sample(sample)
            .expect("sample should be written");
    }
    writer.finalize().expect("WAV should be finalized");

    let (decoded, rate) = read_wav(&path).expect("float WAV should be read");

    assert_eq!(rate, 16_000);
    assert_eq!(decoded, [-0.5, 0.0, 0.75]);
}

#[test]
fn missing_and_corrupt_wavs_return_errors_that_name_the_path() {
    let directory = tempfile::tempdir().expect("temporary directory should be available");
    let missing = directory.path().join("missing.wav");
    let missing_error = read_wav(&missing).expect_err("missing files should fail");
    assert!(
        missing_error
            .to_string()
            .contains(&missing.display().to_string())
    );

    let corrupt = directory.path().join("corrupt.wav");
    fs::write(&corrupt, b"not a wave file").expect("test file should be written");
    let corrupt_error = read_wav(&corrupt).expect_err("corrupt files should fail");
    assert!(
        corrupt_error
            .to_string()
            .contains(&corrupt.display().to_string())
    );
}

#[test]
fn the_header_gives_rate_and_mono_length_without_decoding() {
    let directory = tempfile::tempdir().expect("temporary directory should be available");
    let stereo = directory.path().join("stereo-info.wav");
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: 22_050,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(&stereo, spec).expect("WAV writer should open");
    for _ in 0..7 {
        writer.write_sample(0.5_f32).expect("left sample");
        writer.write_sample(-0.5_f32).expect("right sample");
    }
    writer.finalize().expect("WAV should finalize");

    let info = read_wav_info(&stereo).expect("header should be read");
    assert_eq!(
        info,
        WavInfo {
            sample_rate: 22_050,
            frames: 7
        }
    );
    assert_eq!(read_wav(&stereo).expect("decode").0.len(), info.frames);

    let eight_bit = directory.path().join("eight-bit.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 8_000,
        bits_per_sample: 8,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(&eight_bit, spec).expect("WAV writer should open");
    writer.write_sample(1_i8).expect("sample");
    writer.finalize().expect("WAV should finalize");
    let error = read_wav_info(&eight_bit).unwrap_err().to_string();
    assert!(error.contains("16-bit PCM or 32-bit float"), "{error}");
    assert!(read_wav_info(&directory.path().join("missing.wav")).is_err());
}
