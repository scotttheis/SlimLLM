//! The Images top bar's Tools tab (the Output folder, Keep loaded) and where the status word goes.

use eframe::egui::{self, Button, Rect, Sense, TextStyle, TextWrapMode, pos2, vec2};

use crate::image_state::ImageAction;
use crate::state::{Action, GuiState};
use crate::theme;

const DOT: f32 = 10.0;

pub(crate) fn tools_id() -> egui::Id {
    egui::Id::unique("image-tools")
}

pub(crate) fn menu_item_id(label: &str) -> egui::Id {
    egui::Id::unique(("image-menu-item", label))
}

/// The status dot and word in the top bar.
pub(crate) fn status_id() -> egui::Id {
    egui::Id::unique("image-status")
}

fn center_right_id() -> egui::Id {
    egui::Id::unique("image-center-right")
}

/// Where the center pane ends, for the top bar (one frame behind).
pub(crate) fn remember_center_right(ctx: &egui::Context, x: f32) {
    let before = ctx.data(|d| d.get_temp::<f32>(center_right_id()));
    ctx.data_mut(|d| d.insert_temp(center_right_id(), x));
    if before.is_none_or(|b| (b - x).abs() > 0.5) {
        ctx.request_repaint();
    }
}

/// True on the first frame after another screen (or at start): copies that failed earlier
/// are tried again then.
pub(crate) fn just_shown(ctx: &egui::Context) -> bool {
    let id = egui::Id::unique("image-last-frame");
    let now = ctx.cumulative_frame_nr();
    let before = ctx.data(|d| d.get_temp::<u64>(id));
    ctx.data_mut(|d| d.insert_temp(id, now));
    before.is_none_or(|b| b + 1 < now)
}

pub(crate) fn tools_tab(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let response = crate::view_widgets::tab(ui, "Tools", false);
    ui.interact(response.rect, tools_id(), Sense::hover());
    // A screenshot run asks for the menu to be open.
    if std::mem::take(&mut state.image.open_tools) {
        egui::Popup::open_id(ui.ctx(), egui::Popup::default_response_id(&response));
    }
    let menu = egui::Popup::menu(&response);
    crate::idle_unload::tools_popup(menu, state, |ui, state| tools_menu(ui, state, actions));
}

fn tools_menu(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let image = &state.image;
    let current = match &image.output {
        Some(folder) => format!("Output: {}", folder.display()),
        None => "Output: not picked yet".to_owned(),
    };
    ui.label(theme::muted(ui, current));
    ui.separator();
    let unpicked = image.output.is_none().then_some("No Output folder yet");
    for (label, blocked, action) in [
        ("Output folder…", None, ImageAction::PickOutput),
        ("Open Output folder", unpicked, ImageAction::OpenFolder),
        ("Copy missing pictures now", None, ImageAction::CopyMissing),
    ] {
        // The id is registered inside, so it reads as disabled too.
        let response = ui
            .add_enabled_ui(blocked.is_none(), |ui| {
                let response = ui.add(Button::new(label).frame(false));
                ui.interact(response.rect, menu_item_id(label), Sense::hover());
                response
            })
            .inner
            .on_disabled_hover_text(blocked.unwrap_or_default());
        if response.clicked() {
            actions.push(Action::Image(action));
            ui.close();
        }
    }
    ui.separator();
    crate::idle_unload::keep_loaded_row(ui, state, crate::idle_unload::Tab::Images);
    crate::release_all::menu_item(ui, state, actions);
}

/// Draws the dot and word so they end where the center pane ends, but left of the buttons
/// that start at `buttons_left`. Without room for that, right after the tabs.
pub(crate) fn status(
    ui: &mut egui::Ui,
    color: egui::Color32,
    text: &str,
    tabs_end: f32,
    buttons_left: f32,
    center_y: f32,
) {
    let galley = egui::WidgetText::from(theme::muted(ui, text)).into_galley(
        ui,
        Some(TextWrapMode::Extend),
        f32::INFINITY,
        TextStyle::Body,
    );
    let width = DOT + theme::SP2 + galley.size().x;
    let center_right = ui.ctx().data(|d| d.get_temp::<f32>(center_right_id()));
    let limit = buttons_left - theme::SP3;
    let end = center_right.map_or(limit, |x| x.min(limit));
    let first = tabs_end + theme::SP3;
    let left = (end - width).max(first);
    // In a window too narrow even for that, the word goes and the dot stays.
    let shown = if left + width <= limit { width } else { DOT };
    if left + shown > limit {
        return;
    }
    let height = galley.size().y.max(DOT);
    let rect = Rect::from_min_size(pos2(left, center_y - height * 0.5), vec2(shown, height));
    ui.painter()
        .circle_filled(pos2(left + DOT * 0.5, center_y), 4.0, color);
    if shown > DOT {
        let at = pos2(left + DOT + theme::SP2, center_y - galley.size().y * 0.5);
        ui.painter().galley(at, galley, theme::colors(ui).text);
    }
    ui.interact(rect, status_id(), Sense::hover());
}
