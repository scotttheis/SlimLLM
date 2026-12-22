//! The job board of one hub: which models are being fetched or wait their turn, how far they
//! are, and how to stop them.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use slimllm_core::download::Cancel;
use slimllm_core::models::{Availability, space};

type FreeSpace = Box<dyn Fn(&Path) -> Option<u64> + Send + Sync>;

/// The job board of one hub.
pub(super) struct Jobs {
    /// Held for the whole of a download: one at a time.
    pub(super) queue: tokio::sync::Mutex<()>,
    pub(super) status: Mutex<HashMap<String, Availability>>,
    /// The jobs running or waiting, by model id (a second request for one model waits too).
    cancels: Mutex<HashMap<String, Vec<(u64, Cancel)>>>,
    next_job: AtomicU64,
    pub(super) free_space: FreeSpace,
}

impl Default for Jobs {
    fn default() -> Self {
        Self {
            queue: tokio::sync::Mutex::new(()),
            status: Mutex::default(),
            cancels: Mutex::default(),
            next_job: AtomicU64::new(0),
            free_space: Box::new(space::free_bytes),
        }
    }
}

impl Jobs {
    #[cfg(test)]
    pub(super) fn with_free_space(free: FreeSpace) -> Self {
        Self {
            free_space: free,
            ..Self::default()
        }
    }

    pub(super) fn set(&self, id: &str, state: Availability) {
        self.status
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(id.to_owned(), state);
    }

    /// Stops every job for `id`; false when there is none.
    pub(super) fn cancel(&self, id: &str) -> bool {
        let cancels = self
            .cancels
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(jobs) = cancels.get(id) else {
            return false;
        };
        jobs.iter().for_each(|(_, cancel)| cancel.cancel());
        true
    }

    /// Puts a job for `id` on the board until the returned guard is dropped.
    pub(super) fn start(&self, id: &str) -> Job<'_> {
        let number = self.next_job.fetch_add(1, Ordering::Relaxed);
        let cancel = Cancel::new();
        self.cancels
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .entry(id.to_owned())
            .or_default()
            .push((number, cancel.clone()));
        self.set(id, Availability::Downloading { done: 0, total: 0 });
        Job {
            jobs: self,
            id: id.to_owned(),
            number,
            cancel,
        }
    }
}

/// One job on the board; it leaves the board however the job ends (also when its task is
/// dropped halfway).
pub(super) struct Job<'a> {
    jobs: &'a Jobs,
    id: String,
    number: u64,
    pub(super) cancel: Cancel,
}

impl Drop for Job<'_> {
    fn drop(&mut self) {
        let mut cancels = self
            .jobs
            .cancels
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(jobs) = cancels.get_mut(&self.id) {
            jobs.retain(|(number, _)| *number != self.number);
            if !jobs.is_empty() {
                return;
            }
        }
        cancels.remove(&self.id);
        self.jobs
            .status
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&self.id);
    }
}

#[cfg(test)]
mod tests {
    use super::Jobs;

    #[test]
    fn two_jobs_for_one_model_stay_on_the_board_until_both_end() {
        let jobs = Jobs::default();
        let shown = || jobs.status.lock().unwrap().contains_key("small");
        let first = jobs.start("small");
        drop(jobs.start("small"));
        assert!(shown());
        assert!(jobs.cancel("small") && first.cancel.is_cancelled());
        drop(first);
        assert!(!shown());
        assert!(!jobs.cancel("small"), "nothing left to cancel");
    }
}
