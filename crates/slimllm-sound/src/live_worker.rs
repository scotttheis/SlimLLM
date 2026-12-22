//! Bounded streaming feeder for [`LivePlayer`](crate::LivePlayer).

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex};

use crate::audio_out::AudioOut;
use crate::feed::{self, FeedResult, Feeder, POLL, PauseState, gap_length};
use crate::{LiveClip, PlayEvent};

pub(crate) enum LiveCommand {
    Pause,
    Resume,
    Stop(Sender<()>),
}

pub(crate) struct LiveWorker<T> {
    pub(crate) output: Arc<dyn AudioOut>,
    pub(crate) receiver: Receiver<T>,
    pub(crate) gap_ms: u32,
    pub(crate) commands: Receiver<LiveCommand>,
    pub(crate) events: Sender<PlayEvent>,
    pub(crate) feed_gate: Arc<Mutex<()>>,
    pub(crate) generation: Arc<AtomicU64>,
    pub(crate) queued_ahead: Arc<AtomicUsize>,
}

/// Stop, with the channel that waits for it to have happened.
pub(crate) struct Stop(Option<Sender<()>>);

impl feed::Command for LiveCommand {
    type Interrupt = Stop;

    fn apply(self, pause: &mut PauseState, events: &Sender<PlayEvent>) -> Option<Stop> {
        match self {
            Self::Pause => pause.pause(),
            Self::Resume => pause.resume(events),
            Self::Stop(ack) => return Some(Stop(Some(ack))),
        }
        None
    }

    fn closed() -> Stop {
        Stop(None)
    }
}

enum Next {
    Clip(LiveClip),
    End,
    Stop(Option<Sender<()>>),
}

pub(crate) fn run<T>(worker: LiveWorker<T>)
where
    T: Into<LiveClip>,
{
    let LiveWorker {
        output,
        receiver,
        gap_ms,
        commands,
        events,
        feed_gate,
        generation,
        queued_ahead,
    } = worker;
    let feeder = Feeder {
        output: output.as_ref(),
        commands: &commands,
        events: &events,
        feed_gate: &feed_gate,
        generation: &generation,
    };
    let mut pause = PauseState::default();
    let mut previous_rate = None;
    loop {
        let clip = match next_clip(&receiver, &feeder, &mut pause, &queued_ahead) {
            Next::Clip(clip) => clip,
            Next::End => {
                queued_ahead.store(0, Ordering::Release);
                let _ = events.send(PlayEvent::Finished);
                return;
            }
            Next::Stop(ack) => {
                finish_stop(&receiver, &output, &events, &queued_ahead, ack);
                return;
            }
        };

        if clip.sample_rate == 0 || clip.samples.iter().any(|sample| !sample.is_finite()) {
            queued_ahead.store(0, Ordering::Release);
            let _ = events.send(PlayEvent::LineFailed {
                id: clip.id,
                error: "Invalid audio input: a live clip needs a nonzero sample rate and finite samples".into(),
            });
            continue;
        }

        if let Some(rate) = previous_rate
            && gap_ms > 0
        {
            let frames = gap_length(rate, gap_ms);
            match feeder.feed_segment(
                None,
                frames,
                rate,
                generation.load(Ordering::Acquire),
                &mut pause,
                || {},
            ) {
                FeedResult::Complete => {}
                FeedResult::Interrupted(Stop(ack)) => {
                    finish_stop(&receiver, &output, &events, &queued_ahead, ack);
                    return;
                }
                FeedResult::Failed(error) => {
                    queued_ahead.store(0, Ordering::Release);
                    let _ = events.send(PlayEvent::LineFailed {
                        id: clip.id,
                        error: error.to_string(),
                    });
                    continue;
                }
            }
        }

        let clip_id = clip.id.clone();
        let rate = clip.sample_rate;
        let samples = clip.samples;
        let _ = events.send(PlayEvent::LineStarted(clip_id.clone()));
        match feeder.feed_segment(
            Some(&samples),
            samples.len(),
            rate,
            generation.load(Ordering::Acquire),
            &mut pause,
            || queued_ahead.store(0, Ordering::Release),
        ) {
            FeedResult::Complete => {
                queued_ahead.store(0, Ordering::Release);
                previous_rate = Some(rate);
                let _ = events.send(PlayEvent::LineFinished(clip_id));
            }
            FeedResult::Interrupted(Stop(ack)) => {
                finish_stop(&receiver, &output, &events, &queued_ahead, ack);
                return;
            }
            FeedResult::Failed(error) => {
                output.stop();
                queued_ahead.store(0, Ordering::Release);
                let _ = events.send(PlayEvent::LineFailed {
                    id: clip_id,
                    error: error.to_string(),
                });
            }
        }
    }
}

fn next_clip<T>(
    receiver: &Receiver<T>,
    feeder: &Feeder<'_, LiveCommand>,
    pause: &mut PauseState,
    queued_ahead: &AtomicUsize,
) -> Next
where
    T: Into<LiveClip>,
{
    loop {
        if let Some(Stop(ack)) = feeder.receive(pause) {
            return Next::Stop(ack);
        }
        pause.settle(feeder.output, feeder.events);

        if pause.paused {
            match receiver.try_recv() {
                Ok(clip) => {
                    queued_ahead.store(1, Ordering::Release);
                    return Next::Clip(clip.into());
                }
                Err(TryRecvError::Disconnected) => return Next::End,
                Err(TryRecvError::Empty) => {}
            }
            if let Some(Stop(ack)) = feeder.wait_command(pause) {
                return Next::Stop(ack);
            }
        } else {
            match receiver.recv_timeout(POLL) {
                Ok(clip) => {
                    queued_ahead.store(1, Ordering::Release);
                    return Next::Clip(clip.into());
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return Next::End,
            }
        }
    }
}

fn finish_stop<T>(
    receiver: &Receiver<T>,
    output: &Arc<dyn AudioOut>,
    events: &Sender<PlayEvent>,
    queued_ahead: &AtomicUsize,
    ack: Option<Sender<()>>,
) {
    output.stop();
    queued_ahead.store(0, Ordering::Release);
    while receiver.try_recv().is_ok() {}
    let _ = events.send(PlayEvent::Stopped);
    if let Some(ack) = ack {
        let _ = ack.send(());
    }
}
