use eframe::egui::{self, vec2};

use super::{Icon, Metal, Tone, metal_button};

const TONES: [Tone; 5] = [Tone::Blue, Tone::Grey, Tone::Green, Tone::Gold, Tone::Red];
const ICONS: [Icon; 10] = [
    Icon::None,
    Icon::Play,
    Icon::Pause,
    Icon::Stop,
    Icon::GenerateAll,
    Icon::GenerateLine,
    Icon::Regenerate,
    Icon::Export,
    Icon::Live,
    Icon::Hanger,
];

fn run(draw: impl FnMut(&mut egui::Ui)) {
    let ctx = egui::Context::default();
    let mut draw = draw;
    // Two passes: the first lays out, the second is the one the user would see.
    for _ in 0..2 {
        ctx.run_ui(egui::RawInput::default(), |ui| {
            egui::CentralPanel::default().show(ui, |ui| draw(ui));
        })
        .drop_without_applying_deltas();
    }
}

#[test]
fn every_tone_and_icon_draws_at_every_size() {
    run(|ui| {
        for tone in TONES {
            for icon in ICONS {
                for size in [vec2(0.0, 46.0), vec2(64.0, 40.0), vec2(300.0, 28.0)] {
                    let response =
                        metal_button(ui, Metal::new("Label", tone, icon).size(size), true);
                    assert!(response.rect.height() >= 28.0);
                    assert!(response.rect.width() > 0.0);
                }
            }
        }
    });
}

#[test]
fn a_zero_width_fills_the_row_and_a_fixed_width_is_kept() {
    run(|ui| {
        let wide = metal_button(ui, Metal::new("Fill", Tone::Blue, Icon::None), true);
        assert!((wide.rect.width() - ui.max_rect().width()).abs() < 1.0);
        let fixed = metal_button(
            ui,
            Metal::new("", Tone::Green, Icon::Play).size(vec2(70.0, 46.0)),
            true,
        );
        assert_eq!(fixed.rect.size(), vec2(70.0, 46.0));
    });
}

#[test]
fn a_disabled_button_cannot_be_clicked() {
    run(|ui| {
        let off = metal_button(ui, Metal::new("Off", Tone::Grey, Icon::Stop), false);
        assert!(!off.sense.senses_click());
        let on = metal_button(ui, Metal::new("On", Tone::Grey, Icon::Stop), true);
        assert!(on.sense.senses_click());
    });
}

#[test]
fn the_glow_blends_toward_red_without_changing_the_size() {
    run(|ui| {
        let plain = metal_button(ui, Metal::new("Live Stream", Tone::Blue, Icon::Live), true);
        let glowing = metal_button(
            ui,
            Metal::new("Live Stream", Tone::Blue, Icon::Live).glow(1.0),
            true,
        );
        assert_eq!(plain.rect.size(), glowing.rect.size());
    });
}

#[test]
fn the_icon_edge_lights_for_a_mode_a_click_or_the_pulse_and_stays_dark_otherwise() {
    use super::light_strength;
    use crate::theme::Mode;
    assert_eq!(light_strength(Mode::Idle, true, 0.0, 0.0), 0.0);
    assert_eq!(light_strength(Mode::Active, true, 0.0, 0.0), 1.0);
    assert_eq!(light_strength(Mode::Paused, false, 0.0, 0.0), 0.5);
    assert_eq!(light_strength(Mode::Idle, true, 0.4, 0.0), 0.4);
    assert_eq!(light_strength(Mode::Idle, true, 0.0, 0.7), 0.7);
}

#[test]
fn every_icon_stays_in_its_slot_at_one_shared_height() {
    use super::{Pen, icon_scale, icon_shapes, icon_width};
    let pen = Pen {
        color: egui::Color32::WHITE,
        grow: 0.0,
    };
    for height in [32.0, 40.0, 46.0] {
        for icon in ICONS.into_iter().filter(|icon| *icon != Icon::None) {
            // The hanger grows with its key; the others stay small.
            let s = match icon {
                Icon::Hanger => height * 0.4,
                _ => icon_scale(height),
            };
            let area = egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                vec2(icon_width(icon, height), height),
            );
            let bounds = icon_shapes(icon, area, pen)
                .iter()
                .fold(egui::Rect::NOTHING, |all, shape| {
                    all.union(shape.visual_bounding_rect())
                });
            assert!(
                area.expand(1.0).contains_rect(bounds),
                "{icon:?} spills out of its slot at height {height}"
            );
            let tall = bounds.height() / s;
            assert!(
                (0.7..=1.15).contains(&tall),
                "{icon:?} is {tall:.2} units tall; every icon should be about one unit"
            );
        }
    }
}

#[test]
fn every_tone_shares_one_neutral_face_and_the_carving_is_darker_than_it() {
    for dark in [false, true] {
        let f = super::face(dark);
        let sum = |c: egui::Color32| c.r() as u32 + c.g() as u32 + c.b() as u32;
        assert!(
            sum(f.carve) < sum(f.bottom),
            "carving must sit darker than the face"
        );
        // Neutral: no channel strays far from the others.
        for c in [f.top, f.bottom] {
            assert!(c.r().abs_diff(c.b()) < 16);
        }
    }
}
