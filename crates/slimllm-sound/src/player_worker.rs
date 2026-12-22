//! Command loop for [`Player`](crate::Player).

use std::sync::atomic::AtomicU64;
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex};

use crate::audio_out::AudioOut;
use crate::feed::{self, FeedResult, Feeder, PauseState, gap_length};
use crate::player::{PlayEvent, PlayItem, PlayerCommand};
use crate::wav::read_wav;

pub(crate) struct Run {
    items: Vec<PlayItem>,
    gap_ms: u32,
    generation: u64,
    index: usize,
    pause: PauseState,
}

impl Run {
    fn new(items: Vec<PlayItem>, gap_ms: u32, generation: u64) -> Self {
        Self {
            items,
            gap_ms,
            generation,
            index: 0,
            pause: PauseState::default(),
        }
    }
}

pub(crate) enum Action {
    Stop,
    Shutdown,
    Replace(Run),
}

enum RunResult {
    Finished,
    Interrupted(Action),
}

impl feed::Command for PlayerCommand {
    type Interrupt = Action;

    fn apply(self, pause: &mut PauseState, events: &Sender<PlayEvent>) -> Option<Action> {
        match self {
            Self::Play {
                items,
                gap_ms,
                generation,
            } => return Some(Action::Replace(Run::new(items, gap_ms, generation))),
            Self::Pause => pause.pause(),
            Self::Resume => pause.resume(events),
            Self::Stop => return Some(Action::Stop),
            Self::Shutdown => return Some(Action::Shutdown),
        }
        None
    }

    fn closed() -> Action {
        Action::Shutdown
    }
}

pub(crate) fn run(
    output: Arc<dyn AudioOut>,
    commands: Receiver<PlayerCommand>,
    events: Sender<PlayEvent>,
    feed_gate: Arc<Mutex<()>>,
    generation: Arc<AtomicU64>,
) {
    let mut active: Option<Run> = None;
    loop {
        if active.is_none() {
            match commands.recv() {
                Ok(PlayerCommand::Play {
                    items,
                    gap_ms,
                    generation,
                }) => active = Some(Run::new(items, gap_ms, generation)),
                Ok(PlayerCommand::Stop) => {
                    let _ = events.send(PlayEvent::Stopped);
                }
                Ok(PlayerCommand::Shutdown) | Err(_) => break,
                Ok(PlayerCommand::Pause | PlayerCommand::Resume) => {}
            }
            continue;
        }

        let feeder = Feeder {
            output: output.as_ref(),
            commands: &commands,
            events: &events,
            feed_gate: &feed_gate,
            generation: &generation,
        };
        let result = match active.as_mut() {
            Some(run) => play_run(run, &feeder),
            None => RunResult::Finished,
        };
        match result {
            RunResult::Finished => {
                let _ = events.send(PlayEvent::Finished);
                active = None;
            }
            RunResult::Interrupted(Action::Stop) => {
                let _ = events.send(PlayEvent::Stopped);
                active = None;
            }
            RunResult::Interrupted(Action::Shutdown) => break,
            RunResult::Interrupted(Action::Replace(next)) => {
                output.stop();
                let _ = events.send(PlayEvent::Stopped);
                active = Some(next);
            }
        }
    }
}

fn play_run(run: &mut Run, feeder: &Feeder<'_, PlayerCommand>) -> RunResult {
    let events = feeder.events;
    while run.index < run.items.len() {
        if let Some(action) = feeder.wait_until_ready(&mut run.pause) {
            return RunResult::Interrupted(action);
        }

        let item_id = run.items[run.index].id.clone();
        let item_path = run.items[run.index].path.clone();
        let (samples, sample_rate) = match read_wav(&item_path) {
            Ok(audio) => audio,
            Err(error) => {
                let _ = events.send(PlayEvent::LineFailed {
                    id: item_id,
                    error: error.to_string(),
                });
                run.index += 1;
                continue;
            }
        };

        let _ = events.send(PlayEvent::LineStarted(item_id.clone()));
        match feeder.feed_segment(
            Some(&samples),
            samples.len(),
            sample_rate,
            run.generation,
            &mut run.pause,
            || {},
        ) {
            FeedResult::Interrupted(action) => return RunResult::Interrupted(action),
            FeedResult::Failed(error) => {
                let _ = events.send(PlayEvent::LineFailed {
                    id: item_id.clone(),
                    error: error.to_string(),
                });
                run.index += 1;
                continue;
            }
            FeedResult::Complete => {
                let _ = events.send(PlayEvent::LineFinished(item_id));
            }
        }

        run.index += 1;
        if run.index < run.items.len() && run.gap_ms > 0 {
            let gap_frames = gap_length(sample_rate, run.gap_ms);
            match feeder.feed_segment(
                None,
                gap_frames,
                sample_rate,
                run.generation,
                &mut run.pause,
                || {},
            ) {
                FeedResult::Complete => {}
                FeedResult::Interrupted(action) => return RunResult::Interrupted(action),
                FeedResult::Failed(error) => {
                    let previous = &run.items[run.index - 1];
                    let _ = events.send(PlayEvent::LineFailed {
                        id: previous.id.clone(),
                        error: error.to_string(),
                    });
                }
            }
        }
    }
    RunResult::Finished
}
