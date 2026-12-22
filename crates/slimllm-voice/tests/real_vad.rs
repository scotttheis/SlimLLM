//! Real-model acceptance for task 8.25. Ignored by default (needs the Silero model and some
//! 16 kHz speech clips); run with
//! `SLIMLLM_VOICE_MODELS=C:/Models/Voice SLIMLLM_VOICE_CLIPS=<folder of *.16k.wav> cargo test -p slimllm-voice --test real_vad -- --ignored`.

use std::path::PathBuf;

use slimllm_core::voice_config::VoiceConfig;
use slimllm_sound::wav::read_wav;
use slimllm_voice::segmenter::{SegmentEvent, Segmenter, SegmenterSettings};
use slimllm_voice::traits::{FRAME_SAMPLES, Vad};
use slimllm_voice::vad::SileroVad;

fn env_path(name: &str) -> PathBuf {
    PathBuf::from(std::env::var(name).unwrap_or_else(|_| panic!("set {name}")))
}

fn segments(pcm: &[f32], vad: &mut SileroVad) -> Vec<(usize, usize)> {
    let mut segmenter = Segmenter::new(SegmenterSettings::from_config(&VoiceConfig::default()));
    vad.reset();
    let mut found = Vec::new();
    let mut start = 0;
    for (n, frame) in pcm.as_chunks::<FRAME_SAMPLES>().0.iter().enumerate() {
        match segmenter.feed(frame, vad) {
            Some(SegmentEvent::Started) => start = n,
            Some(SegmentEvent::Finished(_)) => found.push((start, n)),
            _ => {}
        }
    }
    found
}

#[test]
#[ignore = "needs the Silero model and speech clips"]
fn one_segment_per_padded_clip_and_none_in_silence_or_noise() {
    let mut vad = SileroVad::load(&env_path("SLIMLLM_VOICE_MODELS")).unwrap();
    let clips = std::fs::read_dir(env_path("SLIMLLM_VOICE_CLIPS")).unwrap();
    let mut tested = 0;
    for entry in clips.flatten() {
        let path = entry.path();
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        // Only natural clips: the synthetic stock-voice clips contain pauses longer than silence_ms.
        if !name.ends_with(".16k.wav") || name.starts_with("ref_pk_") {
            continue;
        }
        let (clip, rate) = read_wav(&path).unwrap();
        assert_eq!(rate, 16_000);
        let pad = vec![0.0f32; 24_000];
        let pcm = [pad.clone(), clip.clone(), pad].concat();
        let found = segments(&pcm, &mut vad);
        assert_eq!(found.len(), 1, "{path:?}: {found:?}");
        let speech_start = 1.5;
        let begin = found[0].0 as f32 * 512.0 / 16_000.0;
        eprintln!(
            "{path:?} starts at {begin} ends at {}",
            found[0].1 as f32 * 512.0 / 16_000.0
        );
        assert!(
            (begin - speech_start).abs() < 0.5,
            "{path:?} starts at {begin}"
        );
        tested += 1;
    }
    assert!(tested >= 3, "only {tested} clips found");
    assert!(segments(&vec![0.0; 16_000 * 8], &mut vad).is_empty());
    let mut seed = 12345u32;
    let noise: Vec<f32> = (0..16_000 * 8)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((seed >> 8) as f32 / 16_777_216.0 - 0.5) * 0.1
        })
        .collect();
    assert!(segments(&noise, &mut vad).is_empty());
}
