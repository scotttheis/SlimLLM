//! The half-duplex microphone gate (the design notes §3): while the speakers are talking, and
//! for `resume_after_ms` after, microphone frames are dropped so the app never hears itself.
//! Time is passed in (milliseconds on any steady clock), so tests use a fake clock.

/// What to do with the next microphone frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Admission {
    /// Use the frame.
    Pass,
    /// Throw the frame away.
    Drop,
    /// The gate just reopened: reset the VAD and the segmenter, then use the frame.
    Reopened,
}

#[derive(Clone, Debug)]
pub struct MicGate {
    resume_after_ms: u64,
    speaking: bool,
    reopen_at_ms: Option<u64>,
    closed: bool,
}

impl MicGate {
    #[must_use]
    pub fn new(resume_after_ms: u32) -> Self {
        Self {
            resume_after_ms: u64::from(resume_after_ms),
            speaking: false,
            reopen_at_ms: None,
            closed: false,
        }
    }

    /// The speakers started (or are still) talking.
    pub fn begin_speaking(&mut self) {
        self.speaking = true;
        self.reopen_at_ms = None;
        self.closed = true;
    }

    /// The speakers went quiet at `now_ms`; the gate stays shut for `resume_after_ms` more.
    pub fn end_speaking(&mut self, now_ms: u64) {
        if self.speaking {
            self.speaking = false;
            self.reopen_at_ms = Some(now_ms + self.resume_after_ms);
        }
    }

    #[must_use]
    pub fn is_open(&self, now_ms: u64) -> bool {
        !self.speaking && self.reopen_at_ms.is_none_or(|at| now_ms >= at)
    }

    pub fn admit(&mut self, now_ms: u64) -> Admission {
        if !self.is_open(now_ms) {
            self.closed = true;
            return Admission::Drop;
        }
        self.reopen_at_ms = None;
        if std::mem::take(&mut self.closed) {
            Admission::Reopened
        } else {
            Admission::Pass
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_are_dropped_while_speaking_and_for_the_resume_delay_after() {
        let mut gate = MicGate::new(300);
        assert_eq!(gate.admit(0), Admission::Pass);
        gate.begin_speaking();
        assert_eq!(gate.admit(100), Admission::Drop);
        assert_eq!(gate.admit(5_000), Admission::Drop, "still speaking");
        gate.end_speaking(6_000);
        assert_eq!(gate.admit(6_000), Admission::Drop);
        assert_eq!(gate.admit(6_299), Admission::Drop);
        assert_eq!(gate.admit(6_300), Admission::Reopened);
        assert_eq!(gate.admit(6_332), Admission::Pass);
    }

    #[test]
    fn speaking_again_during_the_delay_restarts_it() {
        let mut gate = MicGate::new(300);
        gate.begin_speaking();
        gate.end_speaking(1_000);
        gate.begin_speaking();
        gate.end_speaking(1_200);
        assert_eq!(gate.admit(1_400), Admission::Drop);
        assert_eq!(gate.admit(1_500), Admission::Reopened);
    }

    #[test]
    fn a_gate_that_never_closed_never_reports_reopened() {
        let mut gate = MicGate::new(300);
        for t in 0..5 {
            assert_eq!(gate.admit(t * 32), Admission::Pass);
        }
    }
}
