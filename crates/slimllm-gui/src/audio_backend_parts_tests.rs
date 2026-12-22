use std::sync::{Arc, Mutex};

use super::super::Shared;
use super::take_loaded;

#[test]
fn taking_loaded_resources_from_an_empty_audio_backend_is_safe() {
    let shared = Arc::new(Mutex::new(Shared {
        engine: None,
        taken: None,
        closing: false,
    }));

    let (engine, taken) = take_loaded(&shared);

    assert!(engine.is_none());
    assert!(taken.is_none());
}
