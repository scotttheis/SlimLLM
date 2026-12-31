//! The hanger key before Gestures, and the closet it opens in the left pane, where History
//! shows too: one click on a shirt, other clothes.

use std::path::Path;

use eframe::egui::{self, Pos2, Rect, vec2};
use slimllm_core::closet::EVERYDAY;

use crate::audio_metal::{Icon, sized_picture_key};
use crate::state::{Action, GuiState};
use crate::theme;

#[path = "avatar_closet_art.rs"]
mod art;

pub(crate) fn key_id() -> egui::Id {
    egui::Id::unique("slimllm-avatar-closet-key")
}

pub(crate) fn panel_id() -> egui::Id {
    egui::Id::unique("slimllm-avatar-closet-panel")
}

/// The row of the outfit at `at`; "Everyday" is 0.
pub(crate) fn row_id(at: usize) -> egui::Id {
    egui::Id::unique(("slimllm-avatar-closet-row", at))
}

pub(crate) fn folder_id() -> egui::Id {
    egui::Id::unique("slimllm-avatar-closet-folder")
}

/// "Kora's closet", also for `Kora skin`, which shares it.
fn title(vrm: &Path) -> String {
    let folder = crate::avatar_pick::closet_folder(vrm);
    let name = folder.file_stem().unwrap_or_default().to_string_lossy();
    format!("{name}'s closet")
}

impl GuiState {
    /// There is a closet to open: outfits, or something wrong with them that is worth showing.
    fn has_closet(&self) -> bool {
        let view = &self.avatar_view;
        !view.outfits().is_empty() || !view.closet_problems().is_empty()
    }

    /// The closet takes the place of the conversation now.
    pub(crate) fn closet_shows(&self) -> bool {
        self.avatar_view.closet_open && self.has_closet()
    }
}

/// The key in the character's upper left corner; nothing for a character without a closet.
/// Returns the corner of what stands next to it.
pub(crate) fn key(ui: &mut egui::Ui, state: &mut GuiState, stage: Rect) -> Pos2 {
    let corner = stage.left_top() + vec2(theme::SP3, theme::SP3);
    if !state.has_closet() {
        return corner;
    }
    let open = state.avatar_view.closet_open;
    let side = theme::CONTROL_HEIGHT * crate::avatar_gesture_panel::scale(stage);
    let size = egui::Vec2::splat(side);
    let place = Rect::from_min_size(corner, size);
    let next = place.right_top() + vec2(theme::SP1, 0.0);
    let mut over = ui.new_child(egui::UiBuilder::new().max_rect(place));
    let mut key = sized_picture_key(&mut over, Icon::Hanger, open, size);
    if let Some((vrm, _)) = state.avatar.source() {
        key = key.on_hover_ui(|ui| {
            ui.label(title(vrm));
        });
    }
    ui.interact(key.rect, key_id(), egui::Sense::hover());
    if key.clicked() {
        state.avatar_view.closet_open = !open;
        // Files put there since are found.
        if !open {
            state.avatar_view.gestures_open = false;
            state.avatar.history_open = false;
            state.avatar.refresh();
        }
        return next;
    }
    let closet = ui.ctx().read_response(panel_id()).map(|r| r.rect);
    if open
        && let Some(closet) = closet
        && crate::avatar_menus::clicked_beside(ui, &[key.rect, closet])
    {
        state.avatar_view.closet_open = false;
    }
    next
}

/// The closet, in the left pane.
pub(crate) fn closet(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    ui.interact(
        ui.available_rect_before_wrap(),
        panel_id(),
        egui::Sense::hover(),
    );
    ui.add_space(theme::SP2);
    ui.horizontal(|ui| {
        ui.add_space(theme::SP2);
        if let Some((vrm, _)) = state.avatar.source() {
            ui.label(egui::RichText::new(title(vrm)).strong());
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(theme::SP2);
            let folder = ui.button("Folder").on_hover_text(
                "Open the closet folder. An outfit is a .glb file and a .json file of the same \
                 name.",
            );
            ui.interact(folder.rect, folder_id(), egui::Sense::hover());
            if folder.clicked() {
                actions.push(Action::ShowClosetFolder);
            }
        });
    });
    for problem in state.avatar_view.closet_problems() {
        let text = theme::muted(ui, problem).small();
        ui.add(
            egui::Label::new(text)
                .truncate()
                .show_tooltip_when_elided(false),
        )
        .on_hover_text(problem);
    }
    ui.add_space(theme::SP2);
    egui::ScrollArea::vertical()
        .id_salt("slimllm-closet")
        .auto_shrink([false, false])
        .show_viewport(ui, |ui, seen| shirts(ui, state, seen));
}

fn shirts(ui: &mut egui::Ui, state: &mut GuiState, seen: Rect) {
    let worn = state.avatar_view.wearing().to_owned();
    let others = state.avatar_view.outfits().iter();
    let names = others.map(|outfit| outfit.name.clone());
    let names: Vec<String> = std::iter::once(EVERYDAY.to_owned()).chain(names).collect();
    let plan = art::Plan::new(ui.available_width());
    let row_height = plan.row_height();
    // The closet reaches the foot of the pane; what is not used are empty hangers.
    let filled = names.len().div_ceil(plan.across());
    let rows = filled.max((seen.height() / row_height).floor() as usize);
    let size = vec2(
        ui.available_width(),
        (rows as f32 * row_height).max(seen.height()),
    );
    let (all, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter().with_clip_rect(ui.clip_rect().intersect(all));
    let accent = theme::colors(ui).accent;
    let mut picked = None;
    // One row more than fits: the last shows only its upper part.
    for row in 0..=rows {
        let top = all.top() + row as f32 * row_height;
        if top < all.bottom() {
            art::row(&painter, &plan, all.left(), top);
        }
    }
    for at in 0..(rows + 1) * plan.across() {
        let top = all.top() + (at / plan.across()) as f32 * row_height;
        if top >= all.bottom() {
            break;
        }
        let place = plan.place(all.left(), top, at % plan.across());
        art::hanger(&painter, &plan, place);
        let Some(name) = names.get(at) else {
            continue;
        };
        let shirt = ui
            .interact(place, row_id(at), egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(name);
        shirt.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, true, *name == worn, name)
        });
        let ring = (*name == worn).then_some(accent);
        art::shirt(&painter, &plan, place, at, name, ring, shirt.hovered());
        if shirt.clicked() {
            picked = Some(name);
        }
    }
    art::boards(&painter, &plan, all);
    if let Some(name) = picked
        && let Err(error) = state.avatar_view.wear(name)
    {
        tracing::warn!("closet: {error}");
    }
}

#[cfg(test)]
#[path = "avatar_closet_panel_tests.rs"]
mod tests;
