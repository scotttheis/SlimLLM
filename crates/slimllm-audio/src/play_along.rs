//! Playing a book while it is still being generated: which finished lines may play now, and
//! which line playback has to wait for. Lines always play in book order.

use std::collections::{HashSet, VecDeque};

use crate::book::{Book, LineStatus};
use crate::worker::{Job, LineId, WorkerEvent};

/// Follows one generation job from its start, so playback can join it at any moment.
#[derive(Clone, Debug)]
pub struct PlayAlong {
    /// The lines this job covers, in book order.
    lines: Vec<LineId>,
    /// The lines the job has finished with: spoken, failed or skipped.
    settled: HashSet<LineId>,
    /// The job speaks finished lines again, so their old sound must not play.
    redo: bool,
    /// The lines playback has not reached.
    waiting: VecDeque<LineId>,
}

impl PlayAlong {
    /// `None` for a job playback cannot join: a single line, or a live stream (which plays
    /// by itself).
    #[must_use]
    pub fn new(book: &Book, job: &Job) -> Option<Self> {
        let all = || book.lines.iter().map(|line| line.id.clone());
        let lines: Vec<LineId> = match job {
            Job::GenerateAll | Job::RegenerateAll => all().collect(),
            Job::GenerateSelected(ids) => {
                let ids: HashSet<&LineId> = ids.iter().collect();
                all().filter(|id| ids.contains(id)).collect()
            }
            Job::Regen(_) | Job::LiveStream { .. } => return None,
        };
        Some(Self {
            lines,
            settled: HashSet::new(),
            redo: matches!(job, Job::RegenerateAll),
            waiting: VecDeque::new(),
        })
    }

    /// Notes what the worker reported. Call it for every event of the job.
    pub fn note(&mut self, event: &WorkerEvent) {
        match event {
            WorkerEvent::LineDone { id, .. }
            | WorkerEvent::LineSkipped(id)
            | WorkerEvent::LineFailed { id, .. } => {
                self.settled.insert(id.clone());
            }
            _ => {}
        }
    }

    /// Starts playback from the first line of the job.
    pub fn restart(&mut self) {
        self.waiting = self.lines.iter().cloned().collect();
    }

    /// The next lines that can play, up to the first one still being generated.
    pub fn ready(&mut self, book: &Book) -> Vec<LineId> {
        self.take(book, false)
    }

    /// The job has ended: every remaining line that has sound.
    pub fn rest(&mut self, book: &Book) -> Vec<LineId> {
        self.take(book, true)
    }

    fn take(&mut self, book: &Book, ended: bool) -> Vec<LineId> {
        let mut ready = Vec::new();
        while let Some(id) = self.waiting.front() {
            let settled = self.settled.contains(id);
            let has_sound = book
                .lines
                .iter()
                .any(|line| line.id == *id && line.status == LineStatus::Done);
            if has_sound && (settled || !self.redo) {
                ready.extend(self.waiting.pop_front());
            } else if settled || ended {
                // Failed, empty or never reached: there is nothing to play.
                self.waiting.pop_front();
            } else {
                break;
            }
        }
        ready
    }
}

#[cfg(test)]
#[path = "play_along_tests.rs"]
mod tests;
