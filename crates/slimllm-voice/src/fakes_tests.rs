use super::*;
use crate::settings::VoiceSettings;

#[test]
fn tts_checks_the_voice_and_stops_within_one_chunk() {
    let mut tts = FakeTts::new(&["alba"]);
    let cancel = Cancel::new();
    let mut chunks = 0;
    tts.synthesize("hi", &VoiceId::new("alba"), &cancel, &mut |_| chunks += 1)
        .expect("speaks");
    assert_eq!(chunks, 4);

    let error = tts
        .synthesize("hi", &VoiceId::new("nobody"), &cancel, &mut |_| {})
        .expect_err("unknown voice");
    assert!(matches!(error, VoiceError::UnknownVoice(name) if name == "nobody"));

    let mut seen = 0;
    let stopper = cancel.clone();
    tts.synthesize("hi", &VoiceId::new("alba"), &cancel, &mut |_| {
        seen += 1;
        stopper.set();
    })
    .expect("cancelled run still returns Ok");
    assert_eq!(seen, 1, "the cancel lands before the next chunk");
}

#[test]
fn out_records_chunks_and_stop_empties_it() {
    let out = FakeOut::new();
    out.play(&[0.0; 10], 24_000).expect("play");
    assert!(out.is_playing());
    assert_eq!(out.played(), vec![(10, 24_000)]);
    out.stop();
    assert!(!out.is_playing());
    assert!(out.played().is_empty());
    assert_eq!(out.stop_count(), 1);
}

#[test]
fn vad_follows_its_script_then_the_fallback() {
    let mut vad = FakeVad::new([0.9, 0.1], 0.0);
    let frame = [0.0; FRAME_SAMPLES];
    assert_eq!(vad.speech_prob(&frame), 0.9);
    assert_eq!(vad.speech_prob(&frame), 0.1);
    assert_eq!(vad.speech_prob(&frame), 0.0);
    vad.reset();
    assert_eq!(vad.resets, 1);
}

#[test]
fn the_factory_can_fail_one_engine() {
    let config = VoiceConfig::default();
    let ok = FakeFactory::new();
    assert!(ok.tts(&config).is_ok() && ok.stt(&config).is_ok() && ok.vad(&config).is_ok());
    assert!(ok.audio_in(&config).is_ok() && ok.audio_out(&config).is_ok());
    for engine in ["audio_in", "audio_out", "vad", "stt", "tts"] {
        let factory = FakeFactory {
            fail: Some(engine),
            out: FakeOut::new(),
        };
        let failures = [
            factory.audio_in(&config).is_err(),
            factory.audio_out(&config).is_err(),
            factory.vad(&config).is_err(),
            factory.stt(&config).is_err(),
            factory.tts(&config).is_err(),
        ];
        assert_eq!(
            failures.iter().filter(|f| **f).count(),
            1,
            "only {engine} fails"
        );
    }
}

#[test]
fn settings_round_trip_and_tolerate_unknown_or_missing_fields() {
    let settings = VoiceSettings {
        on: true,
        listen: false,
        speak: true,
        voice: "marius".into(),
        auto_send: false,
    };
    let json = serde_json::to_string(&settings).expect("serialize");
    assert_eq!(
        serde_json::from_str::<VoiceSettings>(&json).expect("parse"),
        settings
    );
    let partial: VoiceSettings =
        serde_json::from_str(r#"{"voice":"jean","future":1}"#).expect("parse");
    assert_eq!(partial.voice, "jean");
    assert!(partial.listen && !partial.on);

    let config = VoiceConfig::default();
    assert_eq!(VoiceSettings::default().effective_voice(&config), "alba");
    assert_eq!(settings.effective_voice(&config), "marius");
    assert!(!VoiceSettings::from_config(&config).on);
}
