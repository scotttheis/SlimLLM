//! Top-level command loop for the Audio generation thread.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};

use crate::session::Session;
use crate::traits::{Cancel, SpeechEngine};
use crate::worker::{GenState, Job, NarratorSource, WorkerCmd, WorkerEvent, WorkerOptions};
use crate::worker_plan::{PlanFailure, snapshot_job};

/// Runs until Shutdown and returns the engine, so the caller can reuse it with another
/// book. After a panic the engine may be in a bad state, so it is dropped instead.
pub(super) fn run_worker(mut worker: WorkerRuntime) -> Option<Box<dyn SpeechEngine>> {
    if catch_unwind(AssertUnwindSafe(|| worker.run())).is_err() {
        tracing::error!("generation worker caught an unexpected panic");
        worker.cancel.cancel();
        worker.emit(WorkerEvent::Error(
            "Generation stopped after an unexpected error.".into(),
        ));
        worker.emit(WorkerEvent::State(GenState::Idle));
        return None;
    }
    Some(worker.engine)
}

pub(crate) struct WorkerRuntime {
    pub(crate) engine: Box<dyn SpeechEngine>,
    pub(crate) session: Arc<Mutex<Session>>,
    pub(crate) narrators: Arc<dyn NarratorSource>,
    pub(crate) commands: Receiver<WorkerCmd>,
    pub(crate) events: Sender<WorkerEvent>,
    pub(crate) live_audio: crate::worker::LiveSender,
    pub(crate) cancel: Cancel,
    pub(crate) busy: Arc<AtomicBool>,
    pub(crate) signal_gate: Arc<Mutex<()>>,
    pub(crate) options: WorkerOptions,
}

pub(crate) enum JobExit {
    Complete,
    Stopped,
    Shutdown,
    Fatal(String),
}

impl WorkerRuntime {
    fn run(&mut self) {
        // Announce Idle without touching `busy`: a Start sent before this thread ran has
        // already set it, and clearing it here made the queued job look finished (session 66).
        if self
            .events
            .send(WorkerEvent::State(GenState::Idle))
            .is_err()
        {
            tracing::debug!("generation event receiver was dropped");
        }
        crate::worker::invoke_wake(&self.options.wake);
        loop {
            let command = match self.commands.recv() {
                Ok(command) => command,
                Err(_) => return,
            };
            match command {
                WorkerCmd::Start(job) => {
                    self.cancel.reset();
                    match self.start_job(job) {
                        JobExit::Complete | JobExit::Stopped => {}
                        JobExit::Shutdown => return,
                        JobExit::Fatal(error) => {
                            self.emit(WorkerEvent::Error(error));
                            self.emit(WorkerEvent::State(GenState::Idle));
                        }
                    }
                }
                WorkerCmd::Pause | WorkerCmd::Continue => {}
                WorkerCmd::Stop => self.finish_stop(),
                WorkerCmd::Shutdown => {
                    self.cancel.cancel();
                    self.emit(WorkerEvent::State(GenState::Idle));
                    return;
                }
            }
        }
    }

    fn start_job(&mut self, job: Job) -> JobExit {
        self.emit(WorkerEvent::State(GenState::Preparing));
        let (engine_id, sample_rate) = {
            let info = self.engine.info();
            (info.id.clone(), info.sample_rate)
        };
        let plan = match snapshot_job(
            &self.session,
            self.narrators.as_ref(),
            job,
            engine_id,
            sample_rate,
        ) {
            Ok(plan) => plan,
            Err(PlanFailure::Session(error)) => return JobExit::Fatal(error),
            Err(PlanFailure::Invalid(error)) => {
                self.emit(WorkerEvent::Error(error));
                self.emit(WorkerEvent::State(GenState::Complete {
                    failed: Vec::new(),
                }));
                return JobExit::Complete;
            }
        };
        self.execute_plan(plan)
    }
}
