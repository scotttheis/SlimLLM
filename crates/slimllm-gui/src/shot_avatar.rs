//! The character in a screenshot: which one, from where, and what it is doing.

use std::time::Duration;

use slimllm_avatar::{Gesture, Style};
use slimllm_core::gestures::{MOODS, NAMES};
use slimllm_core::window::{AvatarOrder, MotionOrder};

use crate::state::GuiState;

#[derive(Debug, Default, PartialEq)]
pub struct AvatarShot {
    /// A file or a name.
    pub source: Option<String>,
    pub face: Option<String>,
    /// Turn, tilt and zoom: from where it is seen.
    pub view: Option<[f32; 3]>,
    pub look: Option<[f32; 2]>,
    /// Taken once it has begun.
    pub gesture: Option<Gesture>,
    pub style: Style,
    /// A motion by name, and how many seconds of it have passed in the picture.
    pub motion: Option<(String, f32)>,
    /// Shown long enough to be seen fully: a place in `slimllm_core::gestures::MOODS`.
    pub mood: Option<usize>,
    /// What it wears.
    pub outfit: Option<String>,
}

/// Numbers with commas between them; `None` unless there are exactly `N`.
fn numbers<const N: usize>(text: &str) -> Option<[f32; N]> {
    let parts: Vec<f32> = text
        .split(',')
        .filter_map(|part| part.trim().parse().ok())
        .collect();
    parts.try_into().ok()
}

impl AvatarShot {
    pub fn from_vars(var: &impl Fn(&str) -> Option<String>) -> Self {
        let gesture = var("SLIMLLM_GUI_SHOT_GESTURE");
        let female = var("SLIMLLM_GUI_SHOT_STYLE")
            .is_some_and(|style| style.trim().eq_ignore_ascii_case("female"));
        let motion = var("SLIMLLM_GUI_SHOT_MOTION").map(|text| match text.split_once('@') {
            Some((name, at)) => (name.to_owned(), at.trim().parse().unwrap_or(1.0)),
            None => (text, 1.0),
        });
        let mood = var("SLIMLLM_GUI_SHOT_MOOD");
        Self {
            motion,
            mood: mood.and_then(|name| MOODS.iter().position(|known| *known == name.trim())),
            source: var("SLIMLLM_GUI_SHOT_AVATAR"),
            outfit: var("SLIMLLM_GUI_SHOT_OUTFIT"),
            face: var("SLIMLLM_GUI_SHOT_FACE"),
            view: var("SLIMLLM_GUI_SHOT_VIEW").and_then(|view| numbers(&view)),
            look: var("SLIMLLM_GUI_SHOT_LOOK").and_then(|look| numbers(&look)),
            gesture: gesture.and_then(|name| Gesture::from_name(name.trim())),
            style: if female { Style::Female } else { Style::Male },
        }
    }

    pub fn begin(&self, state: &mut GuiState) {
        let view = &mut state.avatar_view;
        view.face.clone_from(&self.face);
        view.look = self.look;
        if let Some([turn, tilt, zoom]) = self.view {
            view.camera.set(Some(turn), Some(tilt), Some(zoom));
        }
        if let Some(source) = &self.source {
            state.avatar.show_once(source);
        }
    }

    /// Begins the gesture when the picture is this far away, so that it shows fully by then.
    pub fn before(&mut self, state: &mut GuiState, left: Duration) {
        let left_seconds = left.as_secs_f32();
        state.avatar_view.gestures_open = std::env::var_os("SLIMLLM_GUI_SHOT_GESTURES").is_some();
        state.avatar_view.closet_open = std::env::var_os("SLIMLLM_GUI_SHOT_CLOSET").is_some();
        if let Some(lighting) = std::env::var("SLIMLLM_GUI_SHOT_LIGHT")
            .ok()
            .and_then(|word| crate::avatar_lighting::Lighting::from_word(&word))
        {
            state.avatar_view.lighting = lighting;
        }
        state.avatar_view.lighting_open = std::env::var_os("SLIMLLM_GUI_SHOT_LIGHTS").is_some();
        if std::env::var_os("SLIMLLM_GUI_SHOT_PERSONALITY").is_some() {
            state.avatar.personas.open = true;
        }
        // The answers go nowhere: this folder is not made.
        let nowhere = std::env::temp_dir().join("slimllm-shot");
        if let Some(outfit) = self.outfit.take() {
            let outfit = Some(outfit);
            let order = AvatarOrder::Outfit { outfit };
            state.avatar_view.order(&nowhere, 0, order);
        }
        if let Some((name, _)) = self.motion.take_if(|(_, at)| left_seconds <= *at) {
            let order = AvatarOrder::Motion(MotionOrder {
                play: Some(name),
                ..MotionOrder::default()
            });
            state.avatar_view.order(&nowhere, 0, order);
        }
        if let Some(mood) = self.mood.take_if(|_| left_seconds <= 2.0) {
            state.try_mood(mood);
        }
        let Some(gesture) = self.gesture else { return };
        if left.as_secs_f32() <= gesture.full(self.style) {
            self.gesture = None;
            let at = NAMES.iter().position(|name| *name == gesture.name());
            let female = usize::from(self.style == Style::Female) * NAMES.len();
            state.avatar_view.gestures.ask(at.map(|at| at + female));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gesture_and_a_fold_are_read_by_name() {
        let read = |gesture: &str, style: &str| {
            AvatarShot::from_vars(&|name: &str| match name {
                "SLIMLLM_GUI_SHOT_GESTURE" => Some(gesture.to_owned()),
                "SLIMLLM_GUI_SHOT_STYLE" => Some(style.to_owned()),
                _ => None,
            })
        };
        let good = read("arms-crossed", "Female");
        assert_eq!(good.gesture, Some(Gesture::ArmsCrossed));
        assert_eq!(good.style, Style::Female);
        assert_eq!(read("dance", ""), AvatarShot::default());
        let dressed = AvatarShot::from_vars(&|name: &str| {
            (name == "SLIMLLM_GUI_SHOT_OUTFIT").then(|| "Yoga".to_owned())
        });
        assert_eq!(dressed.outfit.as_deref(), Some("Yoga"));
        let motion = AvatarShot::from_vars(&|name: &str| {
            (name == "SLIMLLM_GUI_SHOT_MOTION").then(|| "dance@0.4".to_owned())
        });
        assert_eq!(motion.motion, Some(("dance".to_owned(), 0.4)));
    }
}
