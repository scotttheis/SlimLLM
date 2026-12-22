//! Commit line outcomes and hand bounded live audio to the consumer.

use std::sync::mpsc::TrySendError;
use std::thread;
use std::time::Duration;

use crate::worker::LiveLine;
use crate::worker_execute::{LineResult, LiveDelivery};
use crate::worker_job::{
    CommitResult, FailureResult, SynthesisResult, TempWav, commit_generated_line,
    record_line_failure,
};
use crate::worker_plan::{PlannedLine, WorkPlan, still_matches};
use crate::worker_run::WorkerRuntime;

impl WorkerRuntime {
    pub(crate) fn finish_line(
        &mut self,
        plan: &WorkPlan,
        line: &PlannedLine,
        result: SynthesisResult,
    ) -> Result<LineResult, String> {
        match result {
            SynthesisResult::Empty => {
                if self.line_matches(line)? {
                    Ok(LineResult::Empty)
                } else {
                    Ok(LineResult::Skipped)
                }
            }
            SynthesisResult::Cancelled => Ok(LineResult::Cancelled),
            SynthesisResult::Failed(error) => self.finish_failure(plan, line, &error),
            SynthesisResult::Generated(generated) if plan.live => {
                let seconds = generated.seconds;
                let check = generated.check;
                let live = LiveLine {
                    id: line.id.clone(),
                    sample_rate: generated.sample_rate,
                    samples: generated.samples,
                };
                match self.deliver_live(line, live)? {
                    LiveDelivery::Sent => Ok(LineResult::Done { seconds, check }),
                    LiveDelivery::Skipped => Ok(LineResult::Skipped),
                    LiveDelivery::Cancelled => Ok(LineResult::Cancelled),
                    LiveDelivery::Disconnected => {
                        Err("The live audio receiver closed before the line was delivered.".into())
                    }
                }
            }
            SynthesisResult::Generated(generated) => {
                let Some(target) = line.target_path.as_ref() else {
                    return Err("The output path for this line is unavailable.".into());
                };
                let staged = match TempWav::write(target, generated.sample_rate, &generated.samples)
                {
                    Ok(staged) => staged,
                    Err(error) => return self.finish_failure(plan, line, &error),
                };
                let _gate = self
                    .signal_gate
                    .lock()
                    .map_err(|_| "The worker control lock is poisoned.".to_owned())?;
                if self.cancel.is_cancelled() {
                    return Ok(LineResult::Cancelled);
                }
                let mut session = self
                    .session
                    .lock()
                    .map_err(|_| "The book lock is poisoned while saving audio.".to_owned())?;
                match commit_generated_line(
                    &mut session,
                    line,
                    &generated,
                    &plan.engine_id,
                    &self.cancel,
                    staged,
                )? {
                    CommitResult::Done => Ok(LineResult::Done {
                        seconds: generated.seconds,
                        check: generated.check,
                    }),
                    CommitResult::Skipped => Ok(LineResult::Skipped),
                    CommitResult::Cancelled => Ok(LineResult::Cancelled),
                }
            }
        }
    }

    fn finish_failure(
        &mut self,
        plan: &WorkPlan,
        line: &PlannedLine,
        error: &str,
    ) -> Result<LineResult, String> {
        let _gate = self
            .signal_gate
            .lock()
            .map_err(|_| "The worker control lock is poisoned.".to_owned())?;
        if self.cancel.is_cancelled() {
            return Ok(LineResult::Cancelled);
        }
        let mut session = self
            .session
            .lock()
            .map_err(|_| "The book lock is poisoned while recording a failure.".to_owned())?;
        if plan.live && !still_matches(&session, line) {
            return Ok(LineResult::Skipped);
        }
        if plan.live {
            return Ok(LineResult::Failed(error.to_owned()));
        }
        match record_line_failure(&mut session, line, error, &self.cancel)
            .map_err(|error| format!("Could not record line failure: {error}"))?
        {
            FailureResult::Recorded => Ok(LineResult::Failed(error.to_owned())),
            FailureResult::Skipped => Ok(LineResult::Skipped),
            FailureResult::Cancelled => Ok(LineResult::Cancelled),
        }
    }

    fn deliver_live(
        &self,
        line: &PlannedLine,
        mut audio: LiveLine,
    ) -> Result<LiveDelivery, String> {
        loop {
            if self.cancel.is_cancelled() {
                return Ok(LiveDelivery::Cancelled);
            }
            if !self.line_matches(line)? {
                return Ok(LiveDelivery::Skipped);
            }
            let sent = self
                .live_audio
                .lock()
                .map_err(|_| "The live audio channel lock is poisoned.".to_owned())?
                .try_send(audio);
            match sent {
                Ok(()) => return Ok(LiveDelivery::Sent),
                Err(TrySendError::Full(line)) => {
                    audio = line;
                    thread::sleep(Duration::from_millis(20));
                }
                // Stop ends the live player right after cancelling: not an error then.
                Err(TrySendError::Disconnected(_)) if self.cancel.is_cancelled() => {
                    return Ok(LiveDelivery::Cancelled);
                }
                Err(TrySendError::Disconnected(_)) => return Ok(LiveDelivery::Disconnected),
            }
        }
    }

    fn line_matches(&self, line: &PlannedLine) -> Result<bool, String> {
        let session = self
            .session
            .lock()
            .map_err(|_| "The book lock is poisoned while checking a line.".to_owned())?;
        Ok(still_matches(&session, line))
    }
}
