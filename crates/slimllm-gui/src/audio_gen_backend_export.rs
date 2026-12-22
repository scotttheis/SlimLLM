//! Save-dialog and background audiobook export work.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use slimllm_audio::book::{Book, LineStatus};
use slimllm_audio::export::{ExportOutcome, ExportProgress, export_book};
use slimllm_audio::session::Session;
use slimllm_audio::traits::Cancel;
use slimllm_core::audio_config::ExportFormat;

use crate::audio_gen::{AudioGenReply, extension};
use crate::folder_dialog::pick_save_file;
use crate::state::GuiState;

use super::{AudioGenBackend, Wake};

pub(super) trait ExportRunner: Send + Sync {
    fn run(
        &self,
        request: ExportRequest<'_>,
        progress: &mut dyn FnMut(ExportProgress),
    ) -> Result<ExportOutcome, String>;
}

pub(super) struct ExportRequest<'a> {
    book: &'a Book,
    book_dir: &'a Path,
    output: &'a Path,
    format: ExportFormat,
    ffmpeg_program: &'a str,
    cancel: &'a Cancel,
}

pub(super) struct FfmpegExporter;

impl ExportRunner for FfmpegExporter {
    fn run(
        &self,
        request: ExportRequest<'_>,
        progress: &mut dyn FnMut(ExportProgress),
    ) -> Result<ExportOutcome, String> {
        export_book(
            request.book,
            request.book_dir,
            request.output,
            request.format,
            request.ffmpeg_program,
            request.cancel,
            progress,
        )
        .map_err(|error| error.to_string())
    }
}

pub(super) struct ExportTask {
    cancel: Cancel,
    thread: JoinHandle<()>,
}

pub(super) fn join_export(task: ExportTask) {
    if task.thread.join().is_err() {
        tracing::error!("audiobook export thread exited unexpectedly");
    }
}

impl AudioGenBackend {
    pub(super) fn choose_export(&mut self, state: &mut GuiState) {
        tracing::debug!("Audio export save dialog requested");
        let Some((book, book_dir, session)) = export_snapshot(state) else {
            state.audio.generation.export_state = crate::audio_gen::ExportState::Idle;
            state.audio.book.message = Some("Open a book first".into());
            return;
        };
        if !has_done_audio(&book) {
            state.audio.generation.export_state = crate::audio_gen::ExportState::Idle;
            state.audio.book.message = Some("No generated audio to export".into());
            return;
        }
        let default_name = state.audio.generation.default_export_name(&book.name);
        let format = state.audio.generation.export_format;
        let start_dir = self.books_dir.clone();
        let ffmpeg = self.ffmpeg_program.clone();
        self.spawn_export(state, move |cancel, send, wake, exporter| {
            let path = pick_save_file(&start_dir, &default_name, &[extension(format)]);
            let Some(path) = path else {
                send_export(&send, &wake, AudioGenReply::ExportDialogCancelled);
                return;
            };
            if cancel.is_cancelled() {
                send_export(&send, &wake, AudioGenReply::ExportDialogCancelled);
                return;
            }
            let _keep_session = session;
            run_export(
                exporter,
                ExportRequest {
                    book: &book,
                    book_dir: &book_dir,
                    output: &path,
                    format,
                    ffmpeg_program: &ffmpeg,
                    cancel: &cancel,
                },
                &send,
                &wake,
            );
        });
    }

    pub(super) fn export_to(&mut self, state: &mut GuiState, output: PathBuf) {
        let Some((book, book_dir, session)) = export_snapshot(state) else {
            state.audio.generation.export_state = crate::audio_gen::ExportState::Idle;
            state.audio.book.message = Some("Open a book first".into());
            return;
        };
        if !has_done_audio(&book) {
            state.audio.generation.export_state = crate::audio_gen::ExportState::Idle;
            state.audio.book.message = Some("No generated audio to export".into());
            return;
        }
        let format = state.audio.generation.export_format;
        let ffmpeg = self.ffmpeg_program.clone();
        self.spawn_export(state, move |cancel, send, wake, exporter| {
            let _keep_session = session;
            run_export(
                exporter,
                ExportRequest {
                    book: &book,
                    book_dir: &book_dir,
                    output: &output,
                    format,
                    ffmpeg_program: &ffmpeg,
                    cancel: &cancel,
                },
                &send,
                &wake,
            );
        });
    }

    fn spawn_export(
        &mut self,
        state: &mut GuiState,
        task: impl FnOnce(Cancel, Sender<AudioGenReply>, Wake, Arc<dyn ExportRunner>) + Send + 'static,
    ) {
        self.reap_export();
        if self.export.is_some() {
            state.audio.generation.export_state = crate::audio_gen::ExportState::Idle;
            state.audio.book.message = Some("An audiobook export is already running".into());
            return;
        }
        let cancel = Cancel::new();
        let thread_cancel = cancel.clone();
        let send = self.replies.clone();
        let wake = Arc::clone(&self.wake);
        let exporter = Arc::clone(&self.exporter);
        let thread = thread::Builder::new()
            .name("slimllm-audio-export".into())
            .spawn(move || task(thread_cancel, send, wake, exporter));
        match thread {
            Ok(thread) => self.export = Some(ExportTask { cancel, thread }),
            Err(error) => {
                state.audio.generation.export_state = crate::audio_gen::ExportState::Idle;
                state.audio.book.message =
                    Some(format!("Could not start audiobook export: {error}"));
            }
        }
    }

    pub(super) fn cancel_export(&mut self) {
        if let Some(export) = self.export.as_ref() {
            export.cancel.cancel();
        }
    }

    pub(super) fn reap_export(&mut self) {
        if self
            .export
            .as_ref()
            .is_some_and(|export| export.thread.is_finished())
            && let Some(export) = self.export.take()
        {
            join_export(export);
        }
    }
}

fn export_snapshot(state: &GuiState) -> Option<(Book, PathBuf, Arc<Mutex<Session>>)> {
    let handle = state.audio.book.session_handle()?;
    let (book, path) = {
        let session = handle.lock().ok()?;
        (session.book().clone(), session.working_dir().to_path_buf())
    };
    Some((book, path, handle))
}

fn has_done_audio(book: &Book) -> bool {
    book.lines
        .iter()
        .any(|line| line.status == LineStatus::Done && line.audio.is_some())
}

fn run_export(
    exporter: Arc<dyn ExportRunner>,
    request: ExportRequest<'_>,
    send: &Sender<AudioGenReply>,
    wake: &Wake,
) {
    send_export(
        send,
        wake,
        AudioGenReply::ExportStarted(request.output.to_path_buf()),
    );
    let result = catch_unwind(AssertUnwindSafe(|| {
        exporter.run(request, &mut |progress| {
            send_export(send, wake, AudioGenReply::ExportProgress(progress));
        })
    }));
    let result = match result {
        Ok(result) => result,
        Err(_) => Err("Audiobook export stopped unexpectedly".into()),
    };
    send_export(send, wake, AudioGenReply::ExportFinished(result));
}

fn send_export(send: &Sender<AudioGenReply>, wake: &Wake, reply: AudioGenReply) {
    if let Err(error) = send.send(reply) {
        tracing::debug!(%error, "Audio controls were closed during export");
    }
    wake();
}

#[cfg(test)]
#[path = "audio_gen_backend_export_tests.rs"]
mod tests;
