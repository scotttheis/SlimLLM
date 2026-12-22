//! Maps the engine's job answers to `Progress` (the image design notes `Progress mapping`).

use crate::{
    api::{Phase, Progress},
    wire::JobAnswer,
};

/// Keeps the highest phase and percent seen, so nothing ever goes back.
#[derive(Debug, Default)]
pub struct ProgressMap {
    drawing: bool,
    best: Option<Progress>,
}

fn rank(phase: Phase) -> u8 {
    match phase {
        Phase::Starting => 0,
        Phase::Reading => 1,
        Phase::Drawing { .. } => 2,
        Phase::Finishing => 3,
    }
}

impl ProgressMap {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the new progress when it moved forward, otherwise `None`.
    pub fn update(&mut self, answer: &JobAnswer) -> Option<Progress> {
        let candidate = self.candidate(answer)?;
        self.advance(candidate)
    }

    fn candidate(&mut self, answer: &JobAnswer) -> Option<Progress> {
        if answer.status == "completed" {
            return Some(Progress {
                phase: Phase::Finishing,
                percent: 100,
            });
        }
        let Some(p) = answer.progress.as_ref() else {
            return (answer.status == "queued" || answer.status == "generating").then_some(
                Progress {
                    phase: Phase::Starting,
                    percent: 2,
                },
            );
        };
        let stage = p.stage.as_deref().unwrap_or("");
        if stage == "sampling"
            && let Some(total) = p.total.filter(|t| *t > 0)
        {
            self.drawing = true;
            let step = p.completed.unwrap_or(0).min(total);
            let percent = 20 + 70 * step / total;
            return Some(Progress {
                phase: Phase::Drawing {
                    step: step as u32,
                    total: total as u32,
                },
                percent: percent as u8,
            });
        }
        let (phase, percent) = if self.drawing {
            match stage {
                "vae_decode" | "tiling" | "encoding" => (Phase::Finishing, 95),
                _ => return None,
            }
        } else {
            match stage {
                "queued" | "waiting" | "executing" | "preparing" => (Phase::Starting, 2),
                "conditioning" | "loading" | "vae_encode" | "tiling" => (Phase::Reading, 10),
                _ => return None,
            }
        };
        Some(Progress { phase, percent })
    }

    fn advance(&mut self, c: Progress) -> Option<Progress> {
        let next = match self.best {
            None => c,
            Some(b) => {
                let phase = if rank(c.phase) > rank(b.phase) {
                    c.phase
                } else if rank(c.phase) == rank(b.phase) {
                    match (c.phase, b.phase) {
                        (Phase::Drawing { step: a, .. }, Phase::Drawing { step: z, .. })
                            if a < z =>
                        {
                            b.phase
                        }
                        _ => c.phase,
                    }
                } else {
                    b.phase
                };
                Progress {
                    phase,
                    percent: c.percent.max(b.percent),
                }
            }
        };
        if self.best == Some(next) {
            return None;
        }
        self.best = Some(next);
        Some(next)
    }
}

#[cfg(test)]
#[path = "progress_tests.rs"]
mod progress_tests;
