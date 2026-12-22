use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use slimllm_audio::book::{BookSettings, LineStatus};
use slimllm_audio::fakes::FakeEngine;
use slimllm_audio::narrators::NarratorStore;
use slimllm_audio::session::Session;
use slimllm_audio::worker::{GenState, Job, WorkerCmd, WorkerEvent, spawn_worker};

use super::for_engine;

#[test]
fn unassigned_lines_use_a_loaded_preset_and_keep_the_no_narrator_assignment() {
    let directory = tempfile::tempdir().unwrap();
    let store = Arc::new(RwLock::new(NarratorStore::empty(directory.path())));
    let engine = FakeEngine::new();
    let source = for_engine(Arc::clone(&store), &engine);
    let session = Session::from_text(
        "Default Voice",
        "A short line.",
        BookSettings::default(),
        None,
    )
    .unwrap();
    let session = Arc::new(Mutex::new(session));
    let worker = spawn_worker(Box::new(engine), Arc::clone(&session), source);

    worker.send(WorkerCmd::Start(Job::GenerateAll)).unwrap();
    let mut completed = false;
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < deadline {
        match worker.events().recv_timeout(Duration::from_millis(50)) {
            Ok(WorkerEvent::State(GenState::Complete { .. })) => {
                completed = true;
                break;
            }
            Ok(_) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    worker.shutdown();

    assert!(completed, "worker did not finish the default voice line");
    let session = session.lock().unwrap();
    assert_eq!(session.book().lines[0].status, LineStatus::Done);
    assert_eq!(session.book().lines[0].audio_narrator, None);
    assert_eq!(session.book().lines[0].narrator, None);
}
