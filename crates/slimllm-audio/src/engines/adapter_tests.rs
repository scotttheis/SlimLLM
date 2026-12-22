use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use any_tts::{AudioSamples, ModelInfo, TtsConfig};

use super::*;
use crate::traits::VoiceRef;

/// A model that hands out `chunks` chunks of 100 samples and counts what it produced.
struct ChunkyModel {
    chunks: usize,
    produced: Arc<AtomicUsize>,
    fail: bool,
}

impl TtsModel for ChunkyModel {
    fn load(_config: TtsConfig) -> Result<Self, TtsError> {
        Err(TtsError::ModelError("not loadable".into()))
    }

    fn synthesize(&self, _request: &SynthesisRequest) -> Result<AudioSamples, TtsError> {
        Ok(AudioSamples::new(vec![0.1; 100 * self.chunks], 24_000))
    }

    fn synthesize_stream(
        &self,
        _request: &SynthesisRequest,
        on_chunk: &mut dyn FnMut(AudioSamples) -> Result<(), TtsError>,
    ) -> Result<(), TtsError> {
        for _ in 0..self.chunks {
            self.produced.fetch_add(1, Ordering::SeqCst);
            on_chunk(AudioSamples::new(vec![0.1; 100], 24_000))?;
        }
        if self.fail {
            return Err(TtsError::ModelError("boom".into()));
        }
        Ok(())
    }

    fn supports_streaming(&self) -> bool {
        true
    }

    fn sample_rate(&self) -> u32 {
        24_000
    }

    fn supported_languages(&self) -> Vec<String> {
        vec!["en".into()]
    }

    fn supported_voices(&self) -> Vec<String> {
        vec!["ann".into(), "bo".into()]
    }

    fn model_info(&self) -> ModelInfo {
        ModelInfo {
            name: "chunky".into(),
            variant: "test".into(),
            parameters: 1,
            sample_rate: 24_000,
            languages: vec!["en".into()],
            voices: self.supported_voices(),
        }
    }
}

fn engine(chunks: usize, fail: bool) -> (AnyTtsEngine, Arc<AtomicUsize>) {
    let produced = Arc::new(AtomicUsize::new(0));
    let model = ChunkyModel {
        chunks,
        produced: produced.clone(),
        fail,
    };
    let info = EngineInfo {
        id: "chunky".into(),
        name: "Chunky".into(),
        sample_rate: 24_000,
        can_clone: false,
        has_presets: true,
        takes_style: false,
        native_speed: false,
        streams: true,
    };
    let build: BuildRequest = Box::new(|req, voices| {
        let VoiceRef::Preset(name) = req.voice else {
            return Err(AudioError::Engine("presets only".into()));
        };
        if !voices.contains(name) {
            return Err(AudioError::UnknownVoice(name.clone()));
        }
        Ok(SynthesisRequest::new(req.text).with_voice(name.as_str()))
    });
    let voices = model.supported_voices();
    (
        AnyTtsEngine::new(info, Box::new(model), voices, build),
        produced,
    )
}

fn request(voice: &VoiceRef) -> SpeakRequest<'_> {
    SpeakRequest {
        text: "hello",
        voice,
        speed: 1.0,
        style: None,
        seed: None,
    }
}

#[test]
fn all_chunks_reach_the_sink() {
    let (mut engine, _) = engine(4, false);
    let voice = VoiceRef::Preset("ann".into());
    let mut total = 0;
    engine
        .synthesize(&request(&voice), &Cancel::new(), &mut |c| total += c.len())
        .unwrap();
    assert_eq!(total, 400);
}

#[test]
fn cancel_stops_at_the_next_chunk_boundary() {
    let (mut engine, produced) = engine(10, false);
    let voice = VoiceRef::Preset("ann".into());
    let cancel = Cancel::new();
    let mut total = 0;
    let outcome = engine.synthesize(&request(&voice), &cancel, &mut |c| {
        total += c.len();
        cancel.cancel();
    });
    assert!(matches!(outcome, Err(AudioError::Cancelled)), "{outcome:?}");
    assert_eq!(total, 100, "only the chunk finished before the cancel");
    assert_eq!(
        produced.load(Ordering::SeqCst),
        2,
        "stopped before chunk three"
    );
}

#[test]
fn a_flag_set_before_the_start_means_nothing_is_made() {
    let (mut engine, produced) = engine(3, false);
    let voice = VoiceRef::Preset("ann".into());
    let cancel = Cancel::new();
    cancel.cancel();
    let outcome = engine.synthesize(&request(&voice), &cancel, &mut |_| {});
    assert!(matches!(outcome, Err(AudioError::Cancelled)));
    assert_eq!(produced.load(Ordering::SeqCst), 0);
}

#[test]
fn an_unknown_voice_is_named_and_nothing_runs() {
    let (mut engine, produced) = engine(3, false);
    let voice = VoiceRef::Preset("zed".into());
    let outcome = engine.synthesize(&request(&voice), &Cancel::new(), &mut |_| {});
    assert!(matches!(outcome, Err(AudioError::UnknownVoice(ref v)) if v == "zed"));
    assert_eq!(produced.load(Ordering::SeqCst), 0);
}

#[test]
fn a_clip_is_refused_by_a_presets_only_engine() {
    let (mut engine, _) = engine(1, false);
    let voice = VoiceRef::Clip {
        wav: "a.wav".into(),
        transcript: None,
    };
    let outcome = engine.synthesize(&request(&voice), &Cancel::new(), &mut |_| {});
    assert!(matches!(outcome, Err(AudioError::Engine(_))));
}

#[test]
fn a_library_failure_becomes_an_engine_error() {
    let (mut engine, _) = engine(1, true);
    let voice = VoiceRef::Preset("bo".into());
    let outcome = engine.synthesize(&request(&voice), &Cancel::new(), &mut |_| {});
    assert!(
        matches!(outcome, Err(AudioError::Engine(ref m)) if m.contains("boom")),
        "{outcome:?}"
    );
}

#[test]
fn capabilities_and_presets_are_reported() {
    let (engine, _) = engine(1, false);
    assert_eq!(engine.info().id, "chunky");
    assert!(engine.info().has_presets && !engine.info().can_clone);
    assert_eq!(engine.presets(), vec!["ann", "bo"]);
}
