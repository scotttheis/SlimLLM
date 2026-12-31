//! The character's gestures: which are switched on, which one a reply sets off, and the
//! Animations list in the personality's pane.

use std::collections::{BTreeMap, BTreeSet};

use eframe::egui;
use slimllm_avatar::{Gesture, Style};
use slimllm_core::feelings;
use slimllm_core::gestures::{CASTS, IDS, LABELS, NAMES, first_sentence, pick};

use crate::avatar_alive::Alive;
use crate::state::{GuiState, Tool};
use crate::theme;
use crate::view_widgets::segmented;

#[derive(Debug, Default)]
pub struct Gestures {
    /// Replies do not set these off (ids from [`IDS`]), for an avatar without its own
    /// list. Saved.
    pub off: BTreeSet<String>,
    /// The same by avatar. Saved.
    pub by: BTreeMap<String, BTreeSet<String>>,
    /// What holds instead while a personality other than Default is chosen.
    pub own: Option<BTreeSet<String>>,
    /// By avatar, one of [`CASTS`]; both when not here. Saved.
    pub casts: BTreeMap<String, String>,
    /// The avatar on screen.
    pub chosen: Option<String>,
    /// Asked for and not yet begun: a place in [`IDS`].
    next: Option<usize>,
    /// With both in use, whose turn it is.
    female_turn: bool,
    /// The reply already looked at: one gesture for each.
    seen: Option<u64>,
    /// The one last begun.
    last: usize,
    /// The one being made now.
    playing: Option<usize>,
}

impl Gestures {
    /// The ones the avatar on screen has switched off itself.
    pub(crate) fn avatars_own(&self) -> &BTreeSet<String> {
        let own = self.chosen.as_ref().and_then(|name| self.by.get(name));
        own.unwrap_or(&self.off)
    }

    /// The ones switched off now.
    fn off_now(&self) -> &BTreeSet<String> {
        self.own.as_ref().unwrap_or_else(|| self.avatars_own())
    }

    /// Ticks or unticks one, where it belongs.
    fn switch(&mut self, id: &str, on: bool) {
        let off = if let Some(own) = &mut self.own {
            own
        } else if let Some(name) = &self.chosen {
            let first = &self.off;
            self.by.entry(name.clone()).or_insert_with(|| first.clone())
        } else {
            &mut self.off
        };
        if on {
            off.remove(id);
        } else {
            off.insert(id.to_owned());
        }
    }

    /// Which the avatar on screen uses.
    fn cast(&self) -> &str {
        self.chosen
            .as_ref()
            .and_then(|name| self.casts.get(name))
            .map_or(CASTS[2], String::as_str)
    }

    /// Whether a button without a choice makes the female movement.
    pub fn female(&self) -> bool {
        self.cast() == CASTS[1]
    }

    /// How the character stands.
    pub fn style(&self) -> Style {
        if self.female() {
            Style::Female
        } else {
            Style::Male
        }
    }

    /// Whether the switch shows the movement at this place in [`IDS`].
    fn shown(&self, at: usize) -> bool {
        match self.cast() {
            "male" => at < NAMES.len(),
            "female" => at >= NAMES.len(),
            _ => true,
        }
    }

    /// Makes the movement at this place in [`IDS`], switched on or not.
    pub fn ask(&mut self, which: Option<usize>) {
        self.next = which.filter(|at| *at < IDS.len()).or(self.next);
    }

    /// Begins what was asked for, unless the character stands still.
    pub fn perform(&mut self, alive: &mut Alive, paused: bool) {
        if let Some(at) = self.next.take().filter(|_| !paused)
            && let Some(gesture) = Gesture::from_name(NAMES[at % NAMES.len()])
        {
            let style = if at < NAMES.len() {
                Style::Male
            } else {
                Style::Female
            };
            alive.play(gesture, style);
            self.last = at;
        }
        self.playing = alive.gesture().map(|_| self.last);
    }

    /// Its id; empty for none.
    pub fn playing(&self) -> String {
        self.playing
            .map_or_else(String::new, |at| IDS[at].to_owned())
    }

    /// The movement a reply makes for `name`: one that is shown and ticked, taking turns
    /// when both are.
    fn answer(&mut self, name: &str) -> Option<usize> {
        let male = NAMES.iter().position(|known| *known == name)?;
        let off = self.off_now();
        let usable = |at: &usize| self.shown(*at) && !off.contains(IDS[*at]);
        let female = male + NAMES.len();
        match (Some(male).filter(usable), Some(female).filter(usable)) {
            (Some(male), Some(female)) => {
                let at = if self.female_turn { female } else { male };
                self.female_turn = !self.female_turn;
                Some(at)
            }
            (male, female) => male.or(female),
        }
    }

    /// The reply said itself what goes with it: its words are not looked at.
    pub fn spoken_for(&mut self, request: Option<u64>) {
        self.seen = request.or(self.seen);
    }

    /// Makes the gesture a reply named, unless it is switched off.
    pub fn reply(&mut self, name: &str) {
        self.next = self.answer(name).or(self.next);
    }

    /// The reply `request` says `text` so far; `complete` when nothing more is coming.
    /// Returns the mood that goes with it, if any.
    fn hear(&mut self, request: u64, text: &str, complete: bool) -> Option<&'static str> {
        if self.seen == Some(request) {
            return None;
        }
        let sentence = first_sentence(text, complete)?;
        self.seen = Some(request);
        if let Some(name) = pick(sentence) {
            self.reply(name);
        }
        feelings::pick(sentence)
    }
}

impl GuiState {
    /// Looks at the reply being written, while its character can be seen.
    pub(crate) fn avatar_hears(&mut self, complete: bool) {
        if self.tool != Tool::Assistant {
            return;
        }
        if let (Some(request), Some(line)) = (self.streaming, self.lines.last()) {
            let view = &mut self.avatar_view;
            if let Some(mood) = view.gestures.hear(request, &line.text, complete) {
                view.feels.add(mood);
            }
        }
    }
}

pub(crate) fn section_id() -> egui::Id {
    egui::Id::unique("slimllm-avatar-animations")
}

/// The switch above the list: male, female or both, kept for this avatar.
fn cast_switch(ui: &mut egui::Ui, gestures: &mut Gestures) {
    let cast = gestures.cast();
    let options = [
        ("Male", cast == CASTS[0]),
        ("Female", cast == CASTS[1]),
        ("Both", cast == CASTS[2]),
    ];
    let clicked = segmented(ui, &options)
        .iter()
        .position(egui::Response::clicked);
    if let (Some(at), Some(name)) = (clicked, gestures.chosen.clone()) {
        gestures.casts.insert(name, CASTS[at].to_owned());
    }
}

/// The Animations list: try each gesture, and switch it on or off.
pub(crate) fn section(ui: &mut egui::Ui, state: &mut GuiState) {
    let can_try = state.avatar.source().is_some() && !state.avatar_view.paused;
    let gestures = &mut state.avatar_view.gestures;
    gestures.chosen.clone_from(&state.avatar.chosen);
    let list = egui::CollapsingHeader::new("Animations")
        .id_salt("avatar-animations")
        .default_open(true)
        .show(ui, |ui| {
            cast_switch(ui, gestures);
            ui.label(theme::muted(ui, "Ticked ones play when a reply fits."));
            let both = gestures.cast() == CASTS[2];
            // Each male movement with its female one under it.
            let pairs = (0..NAMES.len()).flat_map(|at| [at, at + NAMES.len()]);
            for at in pairs.filter(|at| gestures.shown(*at)).collect::<Vec<_>>() {
                let id = IDS[at];
                let mut label = LABELS[at % NAMES.len()].to_owned();
                if both {
                    label += if at < NAMES.len() { " (M)" } else { " (F)" };
                }
                ui.horizontal(|ui| {
                    let mut on = !gestures.off_now().contains(id);
                    if ui.checkbox(&mut on, label).changed() {
                        gestures.switch(id, on);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add_enabled(can_try, egui::Button::new("Try")).clicked() {
                            gestures.ask(Some(at));
                        }
                    });
                });
            }
        });
    ui.interact(
        list.header_response.rect,
        section_id(),
        egui::Sense::hover(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_saved_name_is_a_movement() {
        for name in NAMES {
            assert_eq!(Gesture::from_name(name).map(Gesture::name), Some(name));
        }
        assert_eq!(Gesture::ALL.len(), NAMES.len());
        for (at, id) in IDS.iter().enumerate() {
            let female = if at < NAMES.len() { "" } else { "-f" };
            assert_eq!(*id, format!("{}{female}", NAMES[at % NAMES.len()]));
        }
    }

    #[test]
    fn a_reply_sets_off_one_gesture_unless_it_is_switched_off() {
        let mut gestures = Gestures::default();
        gestures.hear(1, "Yes", false);
        assert_eq!(gestures.next.take(), None);
        gestures.hear(1, "Yes. Hello!", false);
        assert_eq!(gestures.next.take(), Some(1));
        gestures.hear(1, "Yes. Hello!", true);
        assert_eq!(gestures.next.take(), None);
        gestures.off.extend(["nod".into(), "nod-f".into()]);
        gestures.hear(2, "Yes.", true);
        assert_eq!(gestures.next.take(), None);
        gestures.ask(Some(1));
        assert_eq!(gestures.next.take(), Some(1));
    }

    #[test]
    fn each_avatar_keeps_its_switch_and_both_takes_turns() {
        let mut gestures = Gestures {
            chosen: Some("Kyle".into()),
            ..Gestures::default()
        };
        assert_eq!(gestures.answer("nod"), Some(1));
        assert_eq!(gestures.answer("nod"), Some(9));
        gestures.casts.insert("Kyle".into(), "female".into());
        assert_eq!(gestures.answer("nod"), Some(9));
        assert_eq!(gestures.answer("nod"), Some(9));
        gestures.chosen = Some("Another".into());
        assert_eq!(gestures.cast(), "both");
        gestures.off.insert("nod-f".into());
        assert_eq!(gestures.answer("nod"), Some(1));
        assert_eq!(gestures.answer("nod"), Some(1));
    }
}
