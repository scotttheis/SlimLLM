use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use slimllm_audio::book::{BookSettings, LineStatus};
use slimllm_audio::export::{ExportOutcome, ExportProgress, ExportReport};
use slimllm_audio::session::Session;
use slimllm_core::audio_config::ExportFormat;
use slimllm_sound::wav::write_wav;

use super::super::OutputFactory;
use super::{AudioGenBackend, ExportRequest, ExportRunner};
use crate::audio_gen::{AudioGenReply, ExportState};
use crate::state::{Action, GuiState, Tool};

struct TestExporter {
    wait_for_cancel: bool,
}

impl ExportRunner for TestExporter {
    fn run(
        &self,
        request: ExportRequest<'_>,
        progress: &mut dyn FnMut(ExportProgress),
    ) -> Result<ExportOutcome, String> {
        let included = request
            .book
            .lines
            .iter()
            .filter(|line| line.status == LineStatus::Done && line.audio.is_some())
            .count();
        progress(ExportProgress {
            lines_done: 1,
            lines_total: included,
            fraction: 0.4,
        });
        if self.wait_for_cancel {
            for _ in 0..1_000 {
                if request.cancel.is_cancelled() {
                    return Ok(ExportOutcome::Cancelled);
                }
                thread::sleep(Duration::from_millis(1));
            }
        }
        if request.cancel.is_cancelled() {
            return Ok(ExportOutcome::Cancelled);
        }
        fs::write(request.output, format!("done-lines={included}"))
            .map_err(|error| error.to_string())?;
        progress(ExportProgress {
            lines_done: included,
            lines_total: included,
            fraction: 1.0,
        });
        Ok(ExportOutcome::Completed(ExportReport {
            output: request.output.to_path_buf(),
            sample_rate: 24_000,
            sample_count: 24_000,
            duration_seconds: 1.0,
            lines_exported: included,
            lines_skipped: request.book.lines.len().saturating_sub(included),
        }))
    }
}

fn state_with_done_lines() -> GuiState {
    let mut session = Session::from_text(
        "Export Book",
        "First line. Second line. Third line.",
        BookSettings::default(),
        Some("alice".into()),
    )
    .expect("sample session");
    for id in ["1", "3"] {
        let path = session.audio_path(id).expect("audio path");
        fs::create_dir_all(path.parent().expect("audio parent")).expect("audio folder");
        write_wav(&path, 24_000, &vec![0.1; 24_000]).expect("audio file");
        session
            .record_line_done(id, Some("alice".into()), "fake".into(), 1.0)
            .expect("record completed audio");
    }
    let mut state = crate::view::tests::state();
    state.audio.enabled = true;
    state.select_tool(Tool::Audio);
    state.audio.book.install_session(session);
    state
}

fn backend(exporter: Arc<dyn ExportRunner>) -> AudioGenBackend {
    let output_factory: OutputFactory = Arc::new(|| Err("output is unused in export tests".into()));
    AudioGenBackend::with_exporter(
        output_factory,
        "ffmpeg-test".into(),
        PathBuf::new(),
        ExportFormat::Mp3,
        Arc::new(|| {}),
        exporter,
    )
}

fn run_export_to(backend: &mut AudioGenBackend, state: &mut GuiState, path: PathBuf) -> u8 {
    let action = state
        .audio
        .request_export_to(path)
        .expect("export should start");
    let Action::Audio(crate::audio_state::AudioAction::Gen(action)) = action else {
        panic!("expected export action");
    };
    backend.perform(state, action, None);
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut max_percent = 0;
    while Instant::now() < deadline {
        for reply in backend.poll() {
            if let AudioGenReply::ExportProgress(progress) = &reply {
                max_percent = max_percent.max((progress.fraction * 100.0).round() as u8);
            }
            state.on_audio_gen_reply(reply);
        }
        if state.audio.generation.export_state == ExportState::Idle {
            return max_percent;
        }
        thread::sleep(Duration::from_millis(1));
    }
    panic!("export did not complete before timeout");
}

#[test]
fn export_writes_output_and_includes_only_done_lines() {
    let mut state = state_with_done_lines();
    let temp = tempfile::tempdir().expect("temporary folder");
    let output = temp.path().join("Export Book.mp3");
    let mut backend = backend(Arc::new(TestExporter {
        wait_for_cancel: false,
    }));

    let max_percent = run_export_to(&mut backend, &mut state, output.clone());

    assert_eq!(max_percent, 100);
    assert_eq!(
        fs::read_to_string(&output).expect("export output"),
        "done-lines=2"
    );
    assert_eq!(
        state.audio.book.message.as_deref(),
        Some(format!("Saved to {}", output.display()).as_str())
    );
}

#[test]
fn second_export_button_click_cancels_the_background_job() {
    let mut state = state_with_done_lines();
    let temp = tempfile::tempdir().expect("temporary folder");
    let output = temp.path().join("cancelled.mp3");
    let mut backend = backend(Arc::new(TestExporter {
        wait_for_cancel: true,
    }));
    let action = state
        .audio
        .request_export_to(output.clone())
        .expect("export action");
    let Action::Audio(crate::audio_state::AudioAction::Gen(action)) = action else {
        panic!("expected export action");
    };
    backend.perform(&mut state, action, None);

    let cancel = state
        .audio
        .request_cancel_export()
        .expect("second click should cancel");
    assert_eq!(state.audio.generation.export_state, ExportState::Cancelling);
    let Action::Audio(crate::audio_state::AudioAction::Gen(cancel)) = cancel else {
        panic!("expected cancel action");
    };
    backend.perform(&mut state, cancel, None);

    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        for reply in backend.poll() {
            state.on_audio_gen_reply(reply);
        }
        if state.audio.generation.export_state == ExportState::Idle {
            break;
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(state.audio.generation.export_state, ExportState::Idle);
    assert_eq!(
        state.audio.book.message.as_deref(),
        Some("Export cancelled")
    );
    assert!(!output.exists());
}
