use super::*;

fn speak(
    engine: &mut FakeEngine,
    text: &str,
    voice: &VoiceRef,
    cancel: &Cancel,
) -> Result<Vec<f32>, AudioError> {
    let mut samples = Vec::new();
    let req = SpeakRequest {
        text,
        voice,
        speed: 1.0,
        style: None,
        seed: None,
    };
    engine.synthesize(&req, cancel, &mut |chunk| samples.extend_from_slice(chunk))?;
    Ok(samples)
}

#[test]
fn length_follows_the_text() {
    let mut engine = FakeEngine::new();
    let voice = VoiceRef::Preset("alice".into());
    let samples = speak(&mut engine, "twenty characters!!", &voice, &Cancel::new()).unwrap();
    // 19 chars * 0.05 s * 24000 Hz
    assert_eq!(samples.len(), 22_800);
    assert!(samples.iter().all(|s| s.abs() <= 0.5));
}

#[test]
fn a_voice_always_gets_the_same_tone_and_voices_differ() {
    let alice = VoiceRef::Preset("alice".into());
    let bob = VoiceRef::Preset("bob".into());
    assert_eq!(
        FakeEngine::frequency_for(&alice),
        FakeEngine::frequency_for(&alice)
    );
    assert_ne!(
        FakeEngine::frequency_for(&alice),
        FakeEngine::frequency_for(&bob)
    );
}

#[test]
fn unknown_preset_is_an_error() {
    let mut engine = FakeEngine::new();
    let voice = VoiceRef::Preset("nobody".into());
    let error = speak(&mut engine, "hi", &voice, &Cancel::new()).unwrap_err();
    assert!(matches!(error, AudioError::UnknownVoice(name) if name == "nobody"));
}

#[test]
fn chosen_text_fails_and_others_do_not() {
    let mut engine = FakeEngine::new().failing_on("bad line");
    let voice = VoiceRef::Preset("alice".into());
    assert!(speak(&mut engine, "bad line", &voice, &Cancel::new()).is_err());
    assert!(speak(&mut engine, "good line", &voice, &Cancel::new()).is_ok());
}

#[test]
fn cancel_stops_within_one_chunk() {
    let mut engine = FakeEngine::new();
    let voice = VoiceRef::Preset("alice".into());
    let cancel = Cancel::new();
    let mut chunks = 0;
    let text = "a long line that would need many chunks to finish speaking";
    let req = SpeakRequest {
        text,
        voice: &voice,
        speed: 1.0,
        style: None,
        seed: None,
    };
    let result = engine.synthesize(&req, &cancel, &mut |_| {
        chunks += 1;
        cancel.cancel();
    });
    assert!(matches!(result, Err(AudioError::Cancelled)));
    assert_eq!(
        chunks, 1,
        "the chunk in progress ends, the next never starts"
    );
}

#[test]
fn the_factory_loads_its_one_model_only() {
    let factory = FakeFactory;
    let models = factory.installed(&AudioConfig::default());
    assert_eq!(models.len(), 1);
    assert!(factory.load(&models[0], Device::Cpu).is_ok());
    let other = ModelEntry {
        id: "x".into(),
        ..models[0].clone()
    };
    assert!(matches!(
        factory.load(&other, Device::Cpu),
        Err(AudioError::UnknownModel(_))
    ));
}
