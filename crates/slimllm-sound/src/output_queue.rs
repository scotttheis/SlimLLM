//! Lock-free, bounded mono sample queue used by the real-time output callback.

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};

use crate::SoundError;

pub(crate) struct SampleQueue {
    samples: Box<[AtomicU32]>,
    read: AtomicUsize,
    write: AtomicUsize,
    dropped: AtomicU64,
    producer: Mutex<()>,
    /// The device gets silence and nothing is taken.
    paused: AtomicBool,
}

impl SampleQueue {
    pub(crate) fn new(sample_rate: u32) -> Result<Self, SoundError> {
        let capacity = usize::try_from(sample_rate)
            .ok()
            .and_then(|rate| rate.checked_mul(30))
            .filter(|capacity| *capacity > 0)
            .ok_or_else(|| {
                SoundError::InvalidInput("the output sample rate is too large".into())
            })?;
        let samples = std::iter::repeat_with(|| AtomicU32::new(0))
            .take(capacity)
            .collect::<Vec<_>>()
            .into_boxed_slice();
        Ok(Self {
            samples,
            read: AtomicUsize::new(0),
            write: AtomicUsize::new(0),
            dropped: AtomicU64::new(0),
            producer: Mutex::new(()),
            paused: AtomicBool::new(false),
        })
    }

    pub(crate) fn push(&self, input: &[f32]) -> Result<(), SoundError> {
        if input.is_empty() {
            return Ok(());
        }
        let _producer = match self.producer.lock() {
            Ok(guard) => guard,
            Err(_) => {
                return Err(SoundError::StreamConfig(
                    "the output sample queue is unavailable".into(),
                ));
            }
        };

        let capacity = self.samples.len();
        let skipped = input.len().saturating_sub(capacity);
        if skipped > 0 {
            self.dropped.fetch_add(skipped as u64, Ordering::Relaxed);
        }
        let samples = &input[skipped..];

        loop {
            let read = self.read.load(Ordering::Acquire);
            let write = self.write.load(Ordering::Acquire);
            let queued = write.wrapping_sub(read);
            let overflow = queued
                .saturating_add(samples.len())
                .saturating_sub(capacity);
            if overflow == 0 {
                break;
            }
            match self.read.compare_exchange_weak(
                read,
                read.wrapping_add(overflow),
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => {
                    self.dropped.fetch_add(overflow as u64, Ordering::Relaxed);
                    break;
                }
                Err(_) => continue,
            }
        }

        let mut write = self.write.load(Ordering::Relaxed);
        for sample in samples {
            self.samples[write % capacity].store(sample.to_bits(), Ordering::Relaxed);
            write = write.wrapping_add(1);
        }
        self.write.store(write, Ordering::Release);
        Ok(())
    }

    pub(crate) fn set_paused(&self, paused: bool) {
        self.paused.store(paused, Ordering::Release);
    }

    pub(crate) fn pop(&self) -> f32 {
        if self.paused.load(Ordering::Acquire) {
            return 0.0;
        }
        loop {
            let read = self.read.load(Ordering::Acquire);
            let write = self.write.load(Ordering::Acquire);
            if read == write {
                return 0.0;
            }
            let value =
                f32::from_bits(self.samples[read % self.samples.len()].load(Ordering::Relaxed));
            if self
                .read
                .compare_exchange_weak(
                    read,
                    read.wrapping_add(1),
                    Ordering::AcqRel,
                    Ordering::Acquire,
                )
                .is_ok()
            {
                return value;
            }
        }
    }

    pub(crate) fn clear(&self) {
        let _producer = match self.producer.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let write = self.write.load(Ordering::Acquire);
        self.read.store(write, Ordering::Release);
    }

    /// Everything still queued, paused or not, leaving the queue empty. Only for a queue no
    /// stream reads any more.
    pub(crate) fn take(&self) -> Vec<f32> {
        let _producer = match self.producer.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        let read = self.read.load(Ordering::Acquire);
        let queued = self.len();
        let samples = (0..queued)
            .map(|at| &self.samples[read.wrapping_add(at) % self.samples.len()])
            .map(|sample| f32::from_bits(sample.load(Ordering::Relaxed)))
            .collect();
        self.read
            .store(read.wrapping_add(queued), Ordering::Release);
        samples
    }

    pub(crate) fn is_playing(&self) -> bool {
        self.read.load(Ordering::Acquire) != self.write.load(Ordering::Acquire)
    }

    /// Samples queued and not yet taken by the device.
    pub(crate) fn len(&self) -> usize {
        // Read first: `write` only grows, so it cannot be behind the `read` seen here.
        let read = self.read.load(Ordering::Acquire);
        let write = self.write.load(Ordering::Acquire);
        write.wrapping_sub(read).min(self.samples.len())
    }

    pub(crate) fn dropped_samples(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
#[path = "output_queue_tests.rs"]
mod tests;
