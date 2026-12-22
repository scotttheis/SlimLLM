//! Bridges the persistent narrator store to worker snapshots and the loaded-engine default.

use std::sync::{Arc, RwLock};

use slimllm_audio::narrators::NarratorStore;
use slimllm_audio::traits::{SpeechEngine, VoiceRef};
use slimllm_audio::worker::{NarratorSnapshot, NarratorSource};

const DEFAULT_KEY: &str = "\0slimllm-default-voice";

pub(crate) fn for_engine(
    store: Arc<RwLock<NarratorStore>>,
    engine: &dyn SpeechEngine,
) -> Arc<dyn NarratorSource> {
    let engine_id = engine.info().id.clone();
    let default = engine
        .presets()
        .into_iter()
        .next()
        .map(|preset| NarratorSnapshot {
            name: DEFAULT_KEY.to_owned(),
            voice: VoiceRef::Preset(preset),
            speed: 1.0,
            pitch_semitones: 0.0,
            style: None,
        });
    Arc::new(LoadedEngineNarrators {
        store,
        engine_id,
        default,
    })
}

struct LoadedEngineNarrators {
    store: Arc<RwLock<NarratorStore>>,
    engine_id: String,
    default: Option<NarratorSnapshot>,
}

impl NarratorSource for LoadedEngineNarrators {
    fn snapshot(&self, name: &str) -> Option<NarratorSnapshot> {
        if name == DEFAULT_KEY {
            return self.default.clone();
        }
        self.store.read().ok()?.snapshot(name)
    }

    fn default_narrator(&self) -> Option<String> {
        self.default.as_ref().map(|_| DEFAULT_KEY.to_owned())
    }

    fn required_engine(&self, name: &str) -> Option<String> {
        if name == DEFAULT_KEY {
            Some(self.engine_id.clone())
        } else {
            self.store.read().ok()?.required_engine(name)
        }
    }
}

#[cfg(test)]
#[path = "audio_narr_source_tests.rs"]
mod tests;
