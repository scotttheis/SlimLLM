use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::book::BookSettings;
use crate::dsp::{Dsp, peak_normalize, pitch_shift, time_stretch, trim_silence};
use crate::fakes::FakeEngine;
use crate::session::Session;
use crate::traits::VoiceRef;
use crate::wavio::read_wav;
use crate::worker::{
    GenState, Job, NarratorSnapshot, StaticNarrators, WorkerCmd, WorkerEvent, WorkerOptions,
    spawn_worker_with_options,
};

const SAMPLE_RATE: u32 = 24_000;

fn sine(frequency: f32, seconds: f32, amplitude: f32, phase: f32) -> Vec<f32> {
    let length = (SAMPLE_RATE as f32 * seconds) as usize;
    (0..length)
        .map(|index| {
            let angle =
                std::f32::consts::TAU * frequency * index as f32 / SAMPLE_RATE as f32 + phase;
            amplitude * angle.sin()
        })
        .collect()
}

fn rising_zero_crossing_frequency(samples: &[f32], sample_rate: u32) -> f32 {
    let crossings = samples
        .windows(2)
        .filter(|pair| pair[0] <= 0.0 && pair[1] > 0.0)
        .count();
    crossings as f32 * sample_rate as f32 / samples.len() as f32
}

fn assert_frequency_near(samples: &[f32], expected: f32) {
    let measured = rising_zero_crossing_frequency(samples, SAMPLE_RATE);
    assert!(
        (measured - expected).abs() <= expected * 0.02,
        "expected {expected} Hz within 2%, measured {measured} Hz"
    );
}

#[test]
fn octave_up_doubles_frequency_and_keeps_duration() {
    let input = sine(440.0, 1.0, 0.5, 0.37);

    let shifted = pitch_shift(&input, SAMPLE_RATE, 12.0);

    let length_ratio = shifted.len() as f32 / input.len() as f32;
    assert!((length_ratio - 1.0).abs() <= 0.01);
    assert_frequency_near(&shifted, 880.0);
}

#[test]
fn octave_down_halves_frequency() {
    let input = sine(440.0, 1.0, 0.5, 0.37);

    let shifted = pitch_shift(&input, SAMPLE_RATE, -12.0);

    assert_eq!(shifted.len(), input.len());
    assert_frequency_near(&shifted, 220.0);
}

#[test]
fn slower_speed_stretches_duration_without_changing_frequency() {
    let input = sine(440.0, 1.0, 0.5, 0.37);

    let stretched = time_stretch(&input, SAMPLE_RATE, 0.8);

    let length_ratio = stretched.len() as f32 / input.len() as f32;
    assert!((length_ratio - 1.25).abs() <= 1.25 * 0.02);
    assert_frequency_near(&stretched, 440.0);
}

#[test]
fn trim_silence_keeps_fifty_milliseconds_on_each_side() {
    let tone = sine(440.0, 0.5, 0.5, 0.73);
    let mut input = vec![0.0; SAMPLE_RATE as usize];
    input.extend_from_slice(&tone);
    input.extend(std::iter::repeat_n(0.0, SAMPLE_RATE as usize));

    let trimmed = trim_silence(&input, SAMPLE_RATE);

    let kept_silence = SAMPLE_RATE as usize / 20;
    assert_eq!(trimmed.len(), tone.len() + kept_silence * 2);
    assert!(trimmed[..kept_silence].iter().all(|sample| *sample == 0.0));
    assert!(
        trimmed[trimmed.len() - kept_silence..]
            .iter()
            .all(|sample| *sample == 0.0)
    );
}

#[test]
fn trim_silence_does_not_pad_short_silence_to_fifty_milliseconds() {
    let tone = sine(440.0, 0.2, 0.5, 0.73);
    let short_silence = SAMPLE_RATE as usize / 100;
    let mut input = vec![0.0; short_silence];
    input.extend_from_slice(&tone);
    input.extend(std::iter::repeat_n(0.0, short_silence));

    assert_eq!(trim_silence(&input, SAMPLE_RATE), input);
}

#[test]
fn peak_normalize_reaches_minus_one_dbfs_and_handles_silence() {
    let normalized = peak_normalize(&[0.0, 0.25, -0.5, 0.125]);
    let peak = normalized
        .iter()
        .map(|sample| sample.abs())
        .fold(0.0_f32, f32::max);
    assert!((peak - 0.891).abs() <= 0.002);
    assert!(
        peak_normalize(&[0.0; 8])
            .iter()
            .all(|sample| *sample == 0.0)
    );
    assert!(peak_normalize(&[]).is_empty());
}

#[test]
fn neutral_pitch_and_speed_are_exact_pass_throughs() {
    let input = vec![0.0, 0.125, -0.375, 0.25, -0.0625];

    assert_eq!(pitch_shift(&input, SAMPLE_RATE, 0.0), input);
    assert_eq!(time_stretch(&input, SAMPLE_RATE, 1.0), input);
}

#[test]
fn short_and_empty_audio_is_safe_for_each_operation() {
    for input in [Vec::new(), vec![0.25], vec![0.0, -0.2, 0.1]] {
        let stretched = time_stretch(&input, SAMPLE_RATE, 0.8);
        let shifted = pitch_shift(&input, SAMPLE_RATE, 12.0);
        let trimmed = trim_silence(&input, SAMPLE_RATE);
        let normalized = peak_normalize(&input);
        assert!(stretched.len() <= input.len().saturating_mul(2).max(1));
        assert_eq!(shifted.len(), input.len());
        assert!(trimmed.len() <= input.len());
        assert_eq!(normalized.len(), input.len());
    }
}

#[test]
fn dsp_runs_through_worker_post_process_option() {
    let narrator = NarratorSnapshot {
        name: "Reader".into(),
        voice: VoiceRef::Preset("alice".into()),
        speed: 1.0,
        pitch_semitones: 0.0,
        style: None,
    };
    let narrators = Arc::new(StaticNarrators::new([narrator], Some("Reader".into())));
    let session = Arc::new(Mutex::new(
        Session::from_text(
            "DSP worker test",
            "A short line.",
            BookSettings::default(),
            Some("Reader".into()),
        )
        .unwrap(),
    ));
    let options = WorkerOptions::default().with_post_process(Arc::new(Dsp));
    let worker = spawn_worker_with_options(
        Box::new(FakeEngine::new()),
        session.clone(),
        narrators,
        options,
    );
    worker.send(WorkerCmd::Start(Job::GenerateAll)).unwrap();

    loop {
        let event = worker
            .events()
            .recv_timeout(Duration::from_secs(5))
            .expect("worker should complete the DSP test line");
        if matches!(event, WorkerEvent::State(GenState::Complete { .. })) {
            break;
        }
    }

    let path = session.lock().unwrap().audio_path("1").unwrap();
    let (samples, sample_rate) = read_wav(&path).unwrap();
    assert_eq!(sample_rate, SAMPLE_RATE);
    let peak = samples
        .iter()
        .map(|sample| sample.abs())
        .fold(0.0_f32, f32::max);
    assert!((peak - 0.891).abs() <= 0.002);
    worker.shutdown();
}

/// Remembers the speed each post-process call was asked to apply.
#[derive(Default)]
struct SpeedSeen(Mutex<Vec<f32>>);

impl crate::worker::PostProcess for SpeedSeen {
    fn process(&self, samples: Vec<f32>, _rate: u32, narrator: &NarratorSnapshot) -> Vec<f32> {
        self.0.lock().unwrap().push(narrator.speed);
        samples
    }
}

fn speed_seen_by_post_process(native_speed: bool) -> f32 {
    let narrator = NarratorSnapshot {
        name: "Reader".into(),
        voice: VoiceRef::Preset("alice".into()),
        speed: 1.5,
        pitch_semitones: 0.0,
        style: None,
    };
    let narrators = Arc::new(StaticNarrators::new([narrator], Some("Reader".into())));
    let session = Arc::new(Mutex::new(
        Session::from_text("Speed", "One line.", BookSettings::default(), None).unwrap(),
    ));
    let seen = Arc::new(SpeedSeen::default());
    let engine = FakeEngine::new();
    let mut info = crate::traits::SpeechEngine::info(&engine).clone();
    info.native_speed = native_speed;
    let options = WorkerOptions::default().with_post_process(seen.clone());
    let worker = spawn_worker_with_options(
        Box::new(engine.with_info(info)),
        session,
        narrators,
        options,
    );
    worker.send(WorkerCmd::Start(Job::GenerateAll)).unwrap();
    while !matches!(
        worker
            .events()
            .recv_timeout(Duration::from_secs(5))
            .unwrap(),
        WorkerEvent::State(GenState::Complete { .. })
    ) {}
    worker.shutdown();
    let seen = seen.0.lock().unwrap().clone();
    assert_eq!(seen.len(), 1, "{seen:?}");
    seen[0]
}

#[test]
fn speed_is_applied_once_native_by_the_engine_or_by_the_stretch() {
    assert!((speed_seen_by_post_process(true) - 1.0).abs() < f32::EPSILON);
    assert!((speed_seen_by_post_process(false) - 1.5).abs() < f32::EPSILON);
}

#[test]
fn trim_silence_of_pure_silence_keeps_at_most_fifty_milliseconds() {
    let input = vec![0.0; SAMPLE_RATE as usize];
    assert_eq!(
        trim_silence(&input, SAMPLE_RATE).len(),
        SAMPLE_RATE as usize / 20
    );
}
