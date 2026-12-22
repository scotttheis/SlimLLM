use std::sync::mpsc::sync_channel;
use std::time::{Duration, Instant};

use super::*;

fn write_wav(path: &Path, rate: u32, samples: usize) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).expect("create wav");
    for i in 0..samples {
        writer.write_sample((i % 100) as i16 * 100).expect("sample");
    }
    writer.finalize().expect("finalize");
}

#[test]
fn a_16k_clip_becomes_whole_512_sample_frames_and_pads_the_last() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("c.wav");
    write_wav(&path, 16_000, 1300); // 2 full frames + 276 samples
    let mut mic = FileMic::open(&path, false).expect("open");
    assert_eq!(mic.frame_count(), 3);
    let (tx, rx) = sync_channel(8);
    mic.start(tx).expect("start");
    let frames: Vec<_> = rx.iter().collect();
    assert_eq!(frames.len(), 3);
    assert!(frames.iter().all(|f| f.len() == FRAME_SAMPLES));
    assert!(
        frames[2][276..].iter().all(|s| *s == 0.0),
        "tail is padded with silence"
    );
    assert!(frames[2][..276].iter().any(|s| *s != 0.0));
}

#[test]
fn other_rates_are_resampled_to_16k() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("c.wav");
    write_wav(&path, 24_000, 24_000); // one second
    let mic = FileMic::open(&path, false).expect("open");
    let expected = 16_000usize.div_ceil(FRAME_SAMPLES);
    assert!(
        mic.frame_count().abs_diff(expected) <= 1,
        "{} frames for one second",
        mic.frame_count()
    );
}

#[test]
fn real_time_pacing_takes_about_as_long_as_the_audio() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("c.wav");
    write_wav(&path, 16_000, FRAME_SAMPLES * 10); // 10 frames = 320 ms
    let mut mic = FileMic::open(&path, true).expect("open");
    let (tx, rx) = sync_channel(32);
    let started = Instant::now();
    mic.start(tx).expect("start");
    let count = rx.iter().count();
    let took = started.elapsed();
    assert_eq!(count, 10);
    assert!(took >= Duration::from_millis(250), "too fast: {took:?}");
    assert!(took < Duration::from_secs(3), "too slow: {took:?}");
}

#[test]
fn stop_ends_the_source_early_and_twice_is_safe() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("c.wav");
    write_wav(&path, 16_000, FRAME_SAMPLES * 200); // 6.4 s
    let mut mic = FileMic::open(&path, true).expect("open");
    let (tx, rx) = sync_channel(4);
    mic.start(tx).expect("start");
    assert!(mic.start(sync_channel(1).0).is_err(), "no second start");
    let _ = rx.recv();
    let started = Instant::now();
    mic.stop();
    mic.stop();
    assert!(started.elapsed() < Duration::from_secs(1));
    assert!(rx.iter().count() < 200);
}

#[test]
fn a_clip_over_60_seconds_or_a_missing_file_is_rejected() {
    let dir = tempfile::tempdir().expect("tempdir");
    let long = dir.path().join("long.wav");
    write_wav(&long, 16_000, 16_000 * 61);
    let error = FileMic::open(&long, false).err().expect("too long");
    assert!(error.to_string().contains("60 seconds"), "{error}");
    let error = FileMic::open(&dir.path().join("none.wav"), false)
        .err()
        .expect("missing");
    assert!(matches!(error, VoiceError::Io { .. }));
}
