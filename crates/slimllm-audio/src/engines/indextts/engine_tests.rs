use std::path::PathBuf;

use super::{
    AudioError, VoiceRef, clip_voice_path, codes_without_eos, fade_tail_linear, gaussian_noise,
    join_segment, segment_seed,
};

#[test]
fn index_tts_only_accepts_clip_voices() {
    let wav = PathBuf::from("speaker.wav");
    let clip = VoiceRef::Clip {
        wav: wav.clone(),
        transcript: Some("hello".into()),
    };
    assert_eq!(clip_voice_path(&clip).unwrap(), wav);
    let error = clip_voice_path(&VoiceRef::Preset("voice".into())).unwrap_err();
    assert!(matches!(error, AudioError::Engine(message) if message.contains("reference WAV clip")));
}

#[test]
fn generated_eos_is_removed_and_empty_code_sequences_are_rejected() {
    assert_eq!(codes_without_eos(vec![7, 9, 8193, 11]).unwrap(), [7, 9]);
    assert_eq!(codes_without_eos(vec![7, 9]).unwrap(), [7, 9]);
    assert!(codes_without_eos(vec![8193]).is_err());
    assert!(codes_without_eos(vec![8192]).is_err());
}

#[test]
fn later_segments_start_with_two_hundred_ms_of_silence() {
    let audio = join_segment(1, vec![0.25, -0.25]);
    assert_eq!(audio.len(), 4_410 + 2);
    assert!(audio[..4_410].iter().all(|sample| *sample == 0.0));
    assert_eq!(&audio[4_410..], &[0.25, -0.25]);
    assert_eq!(join_segment(0, vec![0.25]), [0.25]);
}

#[test]
fn final_audio_uses_a_twenty_ms_linear_fade() {
    let mut audio = vec![1.0; 6];
    fade_tail_linear(&mut audio, 1_000, 4);
    assert_eq!(&audio[..2], &[1.0, 1.0]);
    assert!((audio[2] - 1.0).abs() < 1e-6);
    assert!((audio[3] - 2.0 / 3.0).abs() < 1e-6);
    assert!((audio[4] - 1.0 / 3.0).abs() < 1e-6);
    assert_eq!(audio[5], 0.0);
}

#[test]
fn segment_noise_is_repeatable_and_segment_streams_differ() {
    let first = segment_seed(17, 0, 1);
    assert_eq!(gaussian_noise(8, first), gaussian_noise(8, first));
    assert_ne!(first, segment_seed(17, 1, 1));
    assert!(
        gaussian_noise(100, first)
            .iter()
            .all(|sample| sample.is_finite())
    );
}
