//! Trying a mood's face by hand: `mood` in `avatar_set`.

use std::time::{Duration, Instant};

use eframe::egui;
use slimllm_avatar::Mood;

use crate::avatar_alive::Alive;
use crate::state::GuiState;

/// In the order of `slimllm_core::gestures::MOODS`: the mood, its name, what to look for,
/// and how many seconds it is held.
const TRIES: [(Mood, &str, &str, f32); 4] = [
    (Mood::Thinking, "Thinking", "Eyes go up", 6.0),
    (Mood::Answering, "Answering", "A relaxed face", 6.0),
    (Mood::Finished, "Finished", "Happy for a moment", 3.0),
    (Mood::Error, "Error", "Sad for a few seconds", 7.0),
];

/// The mood being tried, which covers what the app is doing.
#[derive(Debug, Default)]
pub(crate) struct MoodTry {
    /// Which of `TRIES`, and since when; `None` until its first picture.
    tried: Option<(usize, Option<Instant>)>,
}

/// What to show for one picture.
struct Showing {
    mood: Mood,
    /// Just asked for: start over, even when the same face was the last one.
    again: bool,
    /// Time left of a try.
    left: Option<Duration>,
}

impl MoodTry {
    fn ask(&mut self, at: usize) {
        self.tried = (at < TRIES.len()).then_some((at, None));
    }

    /// Puts the mood of this picture on the character.
    pub(crate) fn wear(&mut self, ui: &egui::Ui, alive: &mut Alive, app: Mood, now: Instant) {
        let showing = self.showing(app, now);
        if showing.again {
            alive.set_mood(Mood::Neutral);
        }
        alive.set_mood(showing.mood);
        if let Some(left) = showing.left {
            ui.ctx().request_repaint_after(left);
        }
    }

    /// `app` is the mood of what the app is doing.
    fn showing(&mut self, app: Mood, now: Instant) -> Showing {
        if let Some((at, since)) = &mut self.tried {
            let again = since.is_none();
            let since = *since.get_or_insert(now);
            let hold = Duration::from_secs_f32(TRIES[*at].3);
            let left = hold.saturating_sub(now.duration_since(since));
            if !left.is_zero() {
                return Showing {
                    mood: TRIES[*at].0,
                    again,
                    left: Some(left),
                };
            }
            self.tried = None;
        }
        Showing {
            mood: app,
            again: false,
            left: None,
        }
    }
}

impl GuiState {
    /// Shows one mood for a few seconds: its place in `slimllm_core::gestures::MOODS`.
    pub(crate) fn try_mood(&mut self, at: usize) {
        // The last reply's face would come back after it.
        self.answer_end = Mood::Neutral;
        self.avatar_view.mood_try.ask(at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_try_covers_the_apps_mood_and_then_gives_way() {
        let mut state = GuiState::new(slimllm_core::client::ClientSettings {
            base_url: "http://127.0.0.1:8080".into(),
            api_key: None,
            model: None,
        });
        state.answer_end = Mood::Finished;
        state.try_mood(2);
        assert_eq!(state.answer_end, Mood::Neutral);
        let start = Instant::now();
        let tries = &mut state.avatar_view.mood_try;
        let first = tries.showing(Mood::Answering, start);
        assert_eq!(first.mood, Mood::Finished);
        assert!(first.again);
        let next = tries.showing(Mood::Answering, start + Duration::from_secs(1));
        assert_eq!(next.mood, Mood::Finished);
        assert!(!next.again);
        let after = tries.showing(Mood::Answering, start + Duration::from_secs(4));
        assert_eq!(after.mood, Mood::Answering);
        assert!(after.left.is_none());
    }

    #[test]
    fn every_mood_of_the_settings_can_be_tried() {
        let names = TRIES.map(|(_, name, _, _)| name.to_lowercase());
        assert_eq!(names, slimllm_core::gestures::MOODS);
    }
}
