//! Per-job execution, pause/resume handling and line result commits.

use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::sync::mpsc::TryRecvError;

use crate::worker::{GenState, WorkerCmd, WorkerEvent};
use crate::worker_job::SynthesisResult;
use crate::worker_plan::{WorkPlan, select_resume_lines};
use crate::worker_run::{JobExit, WorkerRuntime};

impl WorkerRuntime {
    pub(crate) fn execute_plan(&mut self, plan: WorkPlan) -> JobExit {
        let total = plan.lines.len();
        let mut processed = HashSet::new();
        let mut failed = HashSet::new();
        let mut resuming = false;
        self.emit(WorkerEvent::Progress { done: 0, total });

        'job: loop {
            let pending = if resuming {
                match select_resume_lines(&self.session, &plan.lines) {
                    Ok((pending, already_done)) => {
                        for id in already_done {
                            processed.insert(id);
                        }
                        self.emit(WorkerEvent::Progress {
                            done: processed.len().min(total),
                            total,
                        });
                        pending
                    }
                    Err(error) => return JobExit::Fatal(error),
                }
            } else {
                plan.lines.clone()
            };

            if pending.is_empty() {
                let control = self.poll_active_commands();
                if let Some(exit) = self.interrupt_job(control.interrupt) {
                    return exit;
                }
                if control.pause {
                    match self.pause_until_continue() {
                        PauseExit::Continue => {
                            resuming = true;
                            continue 'job;
                        }
                        PauseExit::Stop => return JobExit::Stopped,
                        PauseExit::Shutdown => return JobExit::Shutdown,
                    }
                }
                let failed = failed_in_book_order(&plan, &failed);
                self.emit(WorkerEvent::State(GenState::Complete { failed }));
                return JobExit::Complete;
            }
            self.emit(WorkerEvent::State(GenState::Processing));

            for line in pending {
                let control = self.poll_active_commands();
                if let Some(exit) = self.interrupt_job(control.interrupt) {
                    return exit;
                }
                if control.pause {
                    match self.pause_until_continue() {
                        PauseExit::Continue => {
                            resuming = true;
                            continue 'job;
                        }
                        PauseExit::Stop => return JobExit::Stopped,
                        PauseExit::Shutdown => return JobExit::Shutdown,
                    }
                }
                if self.cancel.is_cancelled() {
                    match self.wait_for_cancel_command() {
                        Interrupt::Stop => {
                            self.finish_stop();
                            return JobExit::Stopped;
                        }
                        Interrupt::Shutdown => {
                            self.emit(WorkerEvent::State(GenState::Idle));
                            return JobExit::Shutdown;
                        }
                    }
                }

                self.emit(WorkerEvent::LineStarted(line.id.clone()));
                let result = if line.text.trim().is_empty() {
                    SynthesisResult::Empty
                } else {
                    crate::worker_job::synthesize_line(
                        self.engine.as_mut(),
                        &line,
                        &plan.settings,
                        &self.cancel,
                        self.options.post_process.as_ref(),
                        self.options.check_range,
                        plan.sample_rate,
                    )
                };

                let control = self.poll_active_commands();
                if let Some(exit) = self.interrupt_job(control.interrupt) {
                    return exit;
                }
                if self.cancel.is_cancelled() {
                    match self.wait_for_cancel_command() {
                        Interrupt::Stop => {
                            self.finish_stop();
                            return JobExit::Stopped;
                        }
                        Interrupt::Shutdown => {
                            self.emit(WorkerEvent::State(GenState::Idle));
                            return JobExit::Shutdown;
                        }
                    }
                }

                let mut pause_after_line = control.pause;
                let line_result = match self.finish_line(&plan, &line, result) {
                    Ok(result) => result,
                    Err(error) => return JobExit::Fatal(error),
                };
                match line_result {
                    LineResult::Done { seconds, check } => {
                        if !plan.live {
                            self.emit(WorkerEvent::LineDone {
                                id: line.id.clone(),
                                secs: seconds as f32,
                                check,
                            });
                        }
                    }
                    LineResult::Failed(error) => {
                        failed.insert(line.id.clone());
                        self.emit(WorkerEvent::LineFailed {
                            id: line.id.clone(),
                            error,
                        });
                    }
                    LineResult::Skipped => self.emit(WorkerEvent::LineSkipped(line.id.clone())),
                    LineResult::Empty | LineResult::Cancelled => {}
                }
                processed.insert(line.id.clone());
                self.emit(WorkerEvent::Progress {
                    done: processed.len().min(total),
                    total,
                });

                let control = self.poll_active_commands();
                if let Some(exit) = self.interrupt_job(control.interrupt) {
                    return exit;
                }
                pause_after_line |= control.pause;
                if pause_after_line {
                    match self.pause_until_continue() {
                        PauseExit::Continue => {
                            resuming = true;
                            continue 'job;
                        }
                        PauseExit::Stop => return JobExit::Stopped,
                        PauseExit::Shutdown => return JobExit::Shutdown,
                    }
                }
            }

            let failed = failed_in_book_order(&plan, &failed);
            self.emit(WorkerEvent::State(GenState::Complete { failed }));
            return JobExit::Complete;
        }
    }

    fn poll_active_commands(&mut self) -> ActiveControl {
        let mut control = ActiveControl::default();
        loop {
            match self.commands.try_recv() {
                Ok(WorkerCmd::Pause) => control.pause = true,
                Ok(WorkerCmd::Continue) => {}
                Ok(WorkerCmd::Start(_)) => {
                    self.emit(WorkerEvent::Error("already generating".into()));
                }
                Ok(WorkerCmd::Stop) => {
                    control.interrupt = Some(Interrupt::Stop);
                    return control;
                }
                Ok(WorkerCmd::Shutdown) => {
                    control.interrupt = Some(Interrupt::Shutdown);
                    return control;
                }
                Err(TryRecvError::Empty) => return control,
                Err(TryRecvError::Disconnected) => {
                    control.interrupt = Some(Interrupt::Shutdown);
                    return control;
                }
            }
        }
    }

    fn pause_until_continue(&mut self) -> PauseExit {
        self.emit(WorkerEvent::State(GenState::Paused));
        loop {
            match self.commands.recv() {
                Ok(WorkerCmd::Pause) => {}
                Ok(WorkerCmd::Continue) => {
                    self.cancel.reset();
                    return PauseExit::Continue;
                }
                Ok(WorkerCmd::Start(_)) => {
                    self.emit(WorkerEvent::Error("already generating".into()));
                }
                Ok(WorkerCmd::Stop) => {
                    self.finish_stop();
                    return PauseExit::Stop;
                }
                Ok(WorkerCmd::Shutdown) | Err(_) => {
                    self.emit(WorkerEvent::State(GenState::Idle));
                    return PauseExit::Shutdown;
                }
            }
        }
    }

    fn wait_for_cancel_command(&mut self) -> Interrupt {
        loop {
            match self.commands.recv() {
                Ok(WorkerCmd::Stop) => return Interrupt::Stop,
                Ok(WorkerCmd::Shutdown) | Err(_) => return Interrupt::Shutdown,
                Ok(WorkerCmd::Start(_)) => {
                    self.emit(WorkerEvent::Error("already generating".into()));
                }
                Ok(WorkerCmd::Pause | WorkerCmd::Continue) => {}
            }
        }
    }

    fn interrupt_job(&mut self, interrupt: Option<Interrupt>) -> Option<JobExit> {
        match interrupt? {
            Interrupt::Stop => {
                self.finish_stop();
                Some(JobExit::Stopped)
            }
            Interrupt::Shutdown => {
                self.emit(WorkerEvent::State(GenState::Idle));
                Some(JobExit::Shutdown)
            }
        }
    }

    pub(crate) fn finish_stop(&mut self) {
        self.cancel.reset();
        self.emit(WorkerEvent::State(GenState::Idle));
    }

    pub(crate) fn emit(&mut self, event: WorkerEvent) {
        if let WorkerEvent::State(state) = &event {
            let is_busy = !matches!(state, GenState::Idle | GenState::Complete { .. });
            self.busy.store(is_busy, Ordering::SeqCst);
        }
        if self.events.send(event).is_err() {
            tracing::debug!("generation event receiver was dropped");
        }
        crate::worker::invoke_wake(&self.options.wake);
    }
}

#[derive(Default)]
struct ActiveControl {
    pause: bool,
    interrupt: Option<Interrupt>,
}

#[derive(Clone, Copy)]
enum Interrupt {
    Stop,
    Shutdown,
}

enum PauseExit {
    Continue,
    Stop,
    Shutdown,
}

pub(crate) enum LineResult {
    Done { seconds: f64, check: bool },
    Failed(String),
    Skipped,
    Empty,
    Cancelled,
}

pub(crate) enum LiveDelivery {
    Sent,
    Skipped,
    Cancelled,
    Disconnected,
}

fn failed_in_book_order(plan: &WorkPlan, failed: &HashSet<String>) -> Vec<String> {
    plan.lines
        .iter()
        .filter(|line| failed.contains(&line.id))
        .map(|line| line.id.clone())
        .collect()
}
