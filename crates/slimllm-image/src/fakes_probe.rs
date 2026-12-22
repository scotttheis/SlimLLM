//! A scripted memory probe for tests.

use std::{
    collections::VecDeque,
    sync::{Mutex, PoisonError},
};

use crate::{plan::Memory, probe::MemoryProbe};

#[derive(Default)]
struct Reading {
    current: Option<Memory>,
    queue: VecDeque<Memory>,
    reads: u32,
}

pub struct FakeProbe {
    memory: Mutex<Reading>,
    process_vram: Mutex<u32>,
}

impl FakeProbe {
    #[must_use]
    pub fn new(memory: Memory) -> Self {
        Self {
            memory: Mutex::new(Reading {
                current: Some(memory),
                ..Reading::default()
            }),
            process_vram: Mutex::new(0),
        }
    }

    /// `None` makes `read` fail like a missing driver. Clears anything queued by `then`.
    pub fn set(&self, memory: Option<Memory>) {
        let mut state = self.memory.lock().unwrap_or_else(PoisonError::into_inner);
        state.current = memory;
        state.queue.clear();
        state.reads = 0;
    }

    /// Queue a reading: the first `read` returns the current one, each later `read` moves to
    /// the next queued reading (the last one stays when the queue runs out).
    pub fn then(&self, memory: Memory) {
        self.memory
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .queue
            .push_back(memory);
    }

    pub fn set_process_vram_mib(&self, mib: u32) {
        *self
            .process_vram
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = mib;
    }
}

impl MemoryProbe for FakeProbe {
    fn read(&self) -> Option<Memory> {
        let mut state = self.memory.lock().unwrap_or_else(PoisonError::into_inner);
        if state.reads > 0
            && let Some(next) = state.queue.pop_front()
        {
            state.current = Some(next);
        }
        state.reads += 1;
        state.current.clone()
    }

    fn process_vram_mib(&self, _pid: u32) -> u32 {
        *self
            .process_vram
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}
