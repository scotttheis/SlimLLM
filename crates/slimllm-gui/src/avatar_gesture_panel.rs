//! The **Gestures** button in the character's upper left corner, and the panel of buttons it
//! opens: one press, one movement.

use eframe::egui::{self, Pos2, Rect, vec2};
use slimllm_avatar::Limb;
use slimllm_core::feelings::GROUPS;
use slimllm_core::gestures::{LABELS, NAMES};

use crate::state::GuiState;
use crate::theme;

/// Ready-made motions of the hands: name and button.
const HANDS: [(&str, &str); 20] = [
    ("thumbs-up", "Thumbs up"),
    ("okay", "Okay"),
    ("v-sign", "Peace"),
    ("point-at-you", "Point at you"),
    ("beckon", "Come here"),
    ("palm", "Palm"),
    ("middle-finger", "Middle finger"),
    ("thumbs-down", "Thumbs down"),
    ("air-quotes", "Air quotes"),
    ("heart-hands", "Heart hands"),
    ("clap", "Clap"),
    ("finger-heart", "Finger heart"),
    ("shaka", "Shaka"),
    ("raised-fist", "Raised fist"),
    ("hands-on-hips", "Hands on hips"),
    ("hands-over-face", "Hide face"),
    ("prayer", "Prayer hands"),
    ("finger-wag", "Finger wag"),
    ("cute", "Cute"),
    ("alluring", "Alluring"),
];
/// Little jokes.
const FUNNY: [(&str, &str); 12] = [
    ("you-thought", "You thought"),
    ("slow-clap", "Slow clap"),
    ("innocent", "Innocent"),
    ("villain", "Villain laugh"),
    ("watching-you", "Watching you"),
    ("cursed-thumbs-up", "Cursed thumb"),
    ("eye-roll", "Eye roll"),
    ("glitch", "Glitch"),
    ("facepalm", "Facepalm"),
    ("finger-guns", "Finger guns"),
    ("mock-apology", "Mock apology"),
    ("bonk", "Bonk"),
];
const MOVES: [(&str, &str); 10] = [
    ("dance", "Dance"),
    ("cheer", "Cheer"),
    ("jump", "Jump"),
    ("spin", "Spin"),
    ("walk", "Walk"),
    ("sit", "Sit"),
    ("stretch", "Stretch"),
    ("salute", "Salute"),
    ("hands-up", "Hands up"),
    ("look-around", "Look around"),
];
type Buttons = &'static [(&'static str, &'static str)];
/// Only while it has them on.
const LIMBS: [(Limb, &str, Buttons); 2] = [
    (
        Limb::Wings,
        "Wings",
        &[
            ("wings-flap", "Flap"),
            ("wings-open", "Spread"),
            ("wings-fold", "Fold"),
        ],
    ),
    (Limb::Tail, "Tail", &[("tail-swish", "Swish")]),
];
const COLUMNS: usize = 2;
const BUTTON: egui::Vec2 = vec2(114.0, 26.0);

enum Press {
    Ready(&'static str),
    Gesture(usize),
}

pub(crate) fn key_id() -> egui::Id {
    egui::Id::unique("slimllm-avatar-gesture-key")
}

fn grid(ui: &mut egui::Ui, title: &str, buttons: &[(Press, &str)]) -> Option<usize> {
    ui.label(theme::muted(ui, title));
    let mut pressed = None;
    egui::Grid::new(title)
        .spacing(vec2(theme::SP1, theme::SP1))
        .show(ui, |ui| {
            for (at, (_, label)) in buttons.iter().enumerate() {
                if ui.add_sized(BUTTON, egui::Button::new(*label)).clicked() {
                    pressed = Some(at);
                }
                if at % COLUMNS == COLUMNS - 1 {
                    ui.end_row();
                }
            }
        });
    ui.add_space(theme::SP2);
    pressed
}

/// One of the two halves of the panel, to open and close.
fn section(ui: &mut egui::Ui, title: &str, contents: impl FnOnce(&mut egui::Ui)) {
    egui::CollapsingHeader::new(egui::RichText::new(title).strong())
        .default_open(true)
        .show_unindented(ui, contents);
}

/// How many times an ordinary button's size the keys here are: twice, where the column has
/// room for that beside the other keys.
pub(crate) fn scale(stage: Rect) -> f32 {
    (stage.width() / 170.0).clamp(1.0, 2.0)
}

/// The button at `corner`, and the panel while it is open.
pub(crate) fn show(ui: &mut egui::Ui, state: &mut GuiState, stage: Rect, corner: Pos2) {
    let space = Rect::from_min_max(corner, stage.right_bottom());
    let mut over = ui.new_child(egui::UiBuilder::new().max_rect(space));
    let open = state.avatar_view.gestures_open;
    let scale = scale(stage);
    let key = over
        .add_sized(
            theme::CONTROL_HEIGHT * scale * vec2(2.8, 1.0),
            egui::Button::new(egui::RichText::new("Gestures").size(theme::TEXT_BODY * scale))
                .selected(open),
        )
        .on_hover_text("Buttons that make the character move");
    over.interact(key.rect, key_id(), egui::Sense::hover());
    if key.clicked() {
        state.avatar_view.gestures_open = !open;
        // One thing at a time.
        state.avatar_view.closet_open &= open;
    }
    let at = key.rect;
    if !state.avatar_view.gestures_open {
        return;
    }
    let limbs = state.avatar_view.limbs();
    let mut press = None;
    let mut stop = false;
    let panel = egui::Area::new(egui::Id::unique("slimllm-avatar-gesture-panel"))
        .fixed_pos(key.rect.left_bottom() + vec2(0.0, theme::SP1))
        .constrain_to(stage)
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                let height = stage.bottom() - key.rect.bottom() - theme::SP4 * 2.0;
                // As in the closet: not the room it took last time.
                ui.set_max_height(height.max(BUTTON.y * 3.0));
                egui::ScrollArea::vertical()
                    .max_height(height.max(BUTTON.y * 3.0))
                    .show(ui, |ui| {
                        ui.add_enabled_ui(!state.avatar_view.paused, |ui| {
                            let ready = |all: &[(&'static str, &'static str)]| {
                                let all = all.iter();
                                all.map(|(name, label)| (Press::Ready(name), *label))
                                    .collect::<Vec<_>>()
                            };
                            let first =
                                usize::from(state.avatar_view.gestures.female()) * NAMES.len();
                            let talk = LABELS.iter().enumerate();
                            let talk = talk.map(|(at, label)| (Press::Gesture(first + at), *label));
                            stop = ui.button("Stop").clicked();
                            let mut show = |ui: &mut egui::Ui, title, mut buttons: Vec<_>| {
                                if let Some(at) = grid(ui, title, &buttons) {
                                    press = Some(buttons.swap_remove(at).0);
                                }
                            };
                            section(ui, "Gestures", |ui| {
                                for (limb, title, buttons) in LIMBS {
                                    if limbs.contains(&limb) {
                                        show(ui, title, ready(buttons));
                                    }
                                }
                                show(ui, "Hands and poses", ready(&HANDS));
                                show(ui, "Funny", ready(&FUNNY));
                                show(ui, "Talking", talk.collect());
                                show(ui, "Moves", ready(&MOVES));
                            });
                            section(ui, "Moods", |ui| {
                                for (title, group) in GROUPS {
                                    show(ui, title, ready(group));
                                }
                            });
                        });
                    });
            });
        });
    match press {
        Some(Press::Ready(name)) => state.avatar_view.play_ready(name),
        Some(Press::Gesture(at)) => {
            state.avatar_view.stand_still();
            state.avatar_view.gestures.ask(Some(at));
        }
        None if stop => state.avatar_view.stand(),
        None => {}
    }
    if crate::avatar_menus::clicked_beside(ui, &[at, panel.response.rect]) {
        state.avatar_view.gestures_open = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_ready_made_motion_has_one_button() {
        let mut buttons: Vec<&str> = HANDS
            .iter()
            .chain(&FUNNY)
            .chain(&MOVES)
            .chain(LIMBS.iter().flat_map(|(_, _, buttons)| *buttons))
            .map(|(name, _)| *name)
            .collect();
        let mut ready = slimllm_avatar::READY.to_vec();
        // Another name for "salute".
        ready.retain(|name| *name != "finger-salute");
        buttons.sort_unstable();
        ready.sort_unstable();
        assert_eq!(buttons, ready);
        let mut moods: Vec<&str> = slimllm_core::feelings::all()
            .map(|(name, _)| name)
            .collect();
        let mut known = slimllm_avatar::FEELINGS.to_vec();
        moods.sort_unstable();
        known.sort_unstable();
        assert_eq!(moods, known);
    }
}
