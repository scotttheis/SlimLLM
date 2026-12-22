use super::*;
use crate::fakes::FakeVad;

fn settings() -> SegmenterSettings {
    SegmenterSettings {
        threshold: 0.5,
        silence_ms: 320,
        min_speech_ms: 128,
        max_utterance_secs: 30,
    }
}

/// A frame whose samples all equal `tag`, so the output shows which frames were kept.
fn frame(tag: f32) -> [f32; FRAME_SAMPLES] {
    [tag; FRAME_SAMPLES]
}

/// Runs a script of per-frame probabilities (frame `n` is tagged `n + 1`); returns events with
/// the index of the frame that produced them.
fn run(script: &[f32], settings: SegmenterSettings) -> (Vec<(usize, SegmentEvent)>, FakeVad) {
    let mut vad = FakeVad::new(script.iter().copied(), 0.0);
    let mut segmenter = Segmenter::new(settings);
    let mut events = Vec::new();
    for (n, _) in script.iter().enumerate() {
        if let Some(event) = segmenter.feed(&frame((n + 1) as f32), &mut vad) {
            events.push((n, event));
        }
    }
    (events, vad)
}

fn speech(frames: usize) -> Vec<f32> {
    vec![0.9; frames]
}

fn silence(frames: usize) -> Vec<f32> {
    vec![0.1; frames]
}

fn tags(samples: &[f32]) -> Vec<f32> {
    samples.chunks(FRAME_SAMPLES).map(|c| c[0]).collect()
}

#[test]
fn an_utterance_starts_on_speech_and_ends_after_the_silence() {
    let script = [silence(3), speech(8), silence(12)].concat();
    let (events, _) = run(&script, settings());
    assert_eq!(events.len(), 2, "{events:?}");
    assert_eq!(events[0], (3, SegmentEvent::Started));
    // 320 ms of silence = 10 frames; the 10th silent frame (index 3+8+9) ends it.
    assert_eq!(events[1].0, 3 + 8 + 9);
    assert!(matches!(events[1].1, SegmentEvent::Finished(_)));
}

#[test]
fn pre_roll_keeps_300_ms_before_the_first_speech_frame() {
    let script = [silence(30), speech(8), silence(12)].concat();
    let (events, _) = run(&script, settings());
    let SegmentEvent::Finished(samples) = &events[1].1 else {
        panic!("{events:?}");
    };
    let kept = tags(samples);
    // 300 ms = ceil(4800 / 512) = 10 pre-roll frames: frames 21..=30 (tags), then speech 31..=38.
    assert_eq!(kept[0], 21.0, "{kept:?}");
    assert_eq!(kept[10], 31.0);
    assert!(kept.contains(&38.0));
}

#[test]
fn trailing_silence_is_trimmed_to_a_short_tail() {
    let script = [speech(8), silence(12)].concat();
    let (events, _) = run(&script, settings());
    let SegmentEvent::Finished(samples) = &events[1].1 else {
        panic!("{events:?}");
    };
    // 8 speech frames + 5 kept tail frames (160 ms).
    assert_eq!(samples.len(), 13 * FRAME_SAMPLES);
}

#[test]
fn a_short_blip_is_too_short() {
    let script = [silence(2), speech(2), silence(12)].concat();
    let (events, _) = run(&script, settings());
    assert_eq!(events.last().unwrap().1, SegmentEvent::TooShort);
}

#[test]
fn a_pause_shorter_than_the_silence_does_not_split_the_utterance() {
    let script = [speech(6), silence(5), speech(6), silence(12)].concat();
    let (events, _) = run(&script, settings());
    assert_eq!(events.len(), 2, "one Started and one Finished: {events:?}");
}

#[test]
fn a_long_utterance_is_cut_at_the_maximum_and_listening_continues() {
    let mut s = settings();
    s.max_utterance_secs = 1; // 16000 samples = 32 frames
    let script = speech(40);
    let (events, _) = run(&script, s);
    let finished: Vec<_> = events
        .iter()
        .filter(|(_, e)| matches!(e, SegmentEvent::Finished(_)))
        .collect();
    assert_eq!(finished.len(), 1, "{events:?}");
    assert_eq!(finished[0].0, 31);
    let SegmentEvent::Finished(samples) = &finished[0].1 else {
        unreachable!()
    };
    assert_eq!(samples.len(), 32 * FRAME_SAMPLES);
    // The speech goes on: a new utterance starts right after the cut.
    assert!(
        events
            .iter()
            .skip(2)
            .any(|(n, e)| *n == 32 && *e == SegmentEvent::Started)
    );
}

#[test]
fn gate_reset_drops_the_open_utterance_and_the_pre_roll_and_resets_the_vad() {
    let mut vad = FakeVad::new(silence(5).into_iter().chain(speech(4)), 0.0);
    let mut segmenter = Segmenter::new(settings());
    for n in 0..9 {
        segmenter.feed(&frame(n as f32), &mut vad);
    }
    assert!(segmenter.is_hearing());
    segmenter.reset(&mut vad);
    assert!(!segmenter.is_hearing());
    assert_eq!(vad.resets, 1);
    // Afterwards nothing from before the reset appears: a new utterance has no old pre-roll.
    let mut vad = FakeVad::new(speech(8).into_iter().chain(silence(12)), 0.0);
    let mut events = Vec::new();
    for n in 0..20 {
        events.extend(segmenter.feed(&frame(100.0 + n as f32), &mut vad));
    }
    let SegmentEvent::Finished(samples) = &events[1] else {
        panic!("{events:?}");
    };
    assert_eq!(tags(samples)[0], 100.0, "no pre-roll from before the reset");
}

#[test]
fn flush_finishes_an_utterance_cut_off_by_the_end_of_the_input() {
    let mut vad = FakeVad::new(speech(8), 0.0);
    let mut segmenter = Segmenter::new(settings());
    for n in 0..8 {
        segmenter.feed(&frame(n as f32), &mut vad);
    }
    assert!(matches!(segmenter.flush(), Some(SegmentEvent::Finished(_))));
    assert_eq!(segmenter.flush(), None);
}
