//! Bounded hand-over between the microphone callback and the worker that resamples it. When the
//! worker falls behind, the oldest samples are dropped, never the newest and
//! never by blocking the audio callback for long.

use std::collections::VecDeque;
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::Duration;

pub(crate) struct InputQueue {
    samples: Mutex<VecDeque<f32>>,
    ready: Condvar,
    capacity: usize,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl InputQueue {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            samples: Mutex::new(VecDeque::new()),
            ready: Condvar::new(),
            capacity: capacity.max(1),
        }
    }

    pub(crate) fn push(&self, input: &[f32]) {
        let mut samples = lock(&self.samples);
        samples.extend(input.iter().copied());
        let overflow = samples.len().saturating_sub(self.capacity);
        if overflow > 0 {
            samples.drain(..overflow);
        }
        drop(samples);
        self.ready.notify_one();
    }

    /// Everything queued, waiting up to `timeout` when nothing is there yet.
    pub(crate) fn take(&self, timeout: Duration) -> Vec<f32> {
        let mut samples = lock(&self.samples);
        if samples.is_empty() {
            samples = match self.ready.wait_timeout(samples, timeout) {
                Ok((guard, _)) => guard,
                Err(poisoned) => poisoned.into_inner().0,
            };
        }
        samples.drain(..).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overflow_drops_the_oldest_samples() {
        let queue = InputQueue::new(4);
        queue.push(&[1.0, 2.0, 3.0]);
        queue.push(&[4.0, 5.0, 6.0]);
        assert_eq!(queue.take(Duration::ZERO), vec![3.0, 4.0, 5.0, 6.0]);
        assert!(queue.take(Duration::from_millis(1)).is_empty());
    }
}
