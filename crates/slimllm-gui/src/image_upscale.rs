//! The Upscale menu under a picture, and what an upscale's card says.

use eframe::egui::{self, Button};
use slimllm_image::Phase;
use slimllm_image::api::Size;
use slimllm_image::ops_types::State;
use slimllm_image::store_types::{Turn, TurnKind};
use slimllm_image::upscale::{FACTORS, target_size};

use crate::image_cards::{button, card_button_id};
use crate::image_state::{ImageAction, ImageState};
use crate::state::Action;
use crate::theme;

pub(crate) const WORKING: &str = "Upscaling your picture...";

/// The running card's line: an upscale has its own words for download and tiles.
pub(crate) fn phase_text(kind: TurnKind, phase: Phase) -> String {
    match (kind, phase) {
        (TurnKind::Upscale, Phase::Reading) => {
            "Downloading the upscaling model (64 MB, first time only)…".to_owned()
        }
        (TurnKind::Upscale, Phase::Drawing { step, total }) => format!("Part {step} of {total}"),
        _ => crate::image_cards::phase_text(phase),
    }
}

/// The new resolution, above an upscaled picture.
pub(crate) fn label(ui: &mut egui::Ui, turn: &Turn) {
    if turn.kind != TurnKind::Upscale {
        return;
    }
    let text = format!("Upscaled to {} × {}", turn.size.width, turn.size.height);
    ui.label(theme::muted(ui, text));
}

/// "Upscale", opening the choice of 2x to 8x with the resolution each gives.
pub(crate) fn menu(ui: &mut egui::Ui, state: &ImageState, turn: &Turn, actions: &mut Vec<Action>) {
    let Some(result) = &turn.result else {
        return;
    };
    let from = Size {
        width: result.width,
        height: result.height,
    };
    let idle = state.status.state == State::Idle;
    let id = card_button_id("Upscale", &turn.id);
    let open = button(ui, Button::new("Upscale…"), id, idle)
        .on_hover_text("Make this picture larger, in a new card below");
    egui::Popup::menu(&open).show(|ui| {
        for factor in FACTORS {
            let target = target_size(from, factor);
            let text = match &target {
                Ok(size) => format!("{factor}x  ({} × {})", size.width, size.height),
                Err(_) => format!("{factor}x  (too big)"),
            };
            let item = card_button_id(&format!("{factor}x"), &turn.id);
            if button(ui, Button::new(text), item, target.is_ok()).clicked() {
                actions.push(Action::Image(ImageAction::Upscale {
                    turn: turn.id.clone(),
                    factor,
                }));
            }
        }
    });
}
