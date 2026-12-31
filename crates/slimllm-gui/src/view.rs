//! Drawing. Each frame draws the whole window from [`GuiState`] and returns the actions the
//! user's clicks and keys asked for; the backend performs them.
//!
//! Layout: top bar, full-width status bar, chat history on the left, "Model and settings"
//! on the right, and in the middle one centered column with the feed and, directly under
//! it, the input box.

use eframe::egui::{self, Frame, Key, Rect, UiBuilder};

use crate::prefs::{PaneWidths, apply_resets, remember_width, right_pane};
use crate::state::{Action, GuiState};
use crate::theme;

#[path = "view_hf.rs"]
mod view_hf;

#[cfg(test)]
pub(crate) use crate::view_feed::feed_id;
#[cfg(test)]
pub(crate) use crate::view_input::input_id;

/// Draws the window. Bars and side panels first (they take their edge), then the column.
pub fn draw(ui: &mut egui::Ui, state: &mut GuiState) -> Vec<Action> {
    let mut actions = Vec::new();
    // Esc in a dialog answers that dialog; it must not also stop the answer.
    let confirming_audio = {
        #[cfg(feature = "audio")]
        {
            state.audio.confirm_modal.is_some()
                || state.audio.book.clear_lines_confirmation
                || state.audio.generation.regenerate_confirmation
        }
        #[cfg(not(feature = "audio"))]
        {
            false
        }
    };
    let approving = state.tools.approval.is_some()
        || state.server_requests.active.is_some()
        || confirming_audio
        || state.image.confirm_gpu_action.is_some()
        || state.update.shown();
    // Esc that closes a Help window must not also close the ribbon.
    let help_open = state.ribbon.help.is_some();
    egui::Panel::top("bar")
        .frame(theme::panel_frame(ui))
        .show(ui, |ui| {
            if state.tool == crate::state::Tool::Images {
                crate::image_view::top_bar(ui, state, &mut actions);
            } else {
                crate::view_ribbon::top_bar(ui, state, &mut actions);
            }
        });
    egui::Panel::bottom("status")
        .frame(
            theme::panel_frame(ui)
                .inner_margin(egui::Margin::symmetric(theme::SP3 as i8, theme::SP1 as i8)),
        )
        .show(ui, |ui| {
            let vram = vram_status(state);
            let text = state.status_text();
            status_line(ui, &text, vram.as_deref(), state, &mut actions);
        });
    crate::view_setup::panel(ui, state, &mut actions);
    // A missing engine belongs to first-run setup, even after that panel is dismissed.
    if !state.setup.chat_engine_needs_setup() {
        crate::view_engine::failure_panel(ui, state, &mut actions);
    }
    side_panels(ui, state, &mut actions);
    crate::gpu_handback::release_banner(ui, state, &mut actions);
    egui::CentralPanel::default()
        .frame(theme::canvas_frame(ui))
        .show(ui, |ui| {
            if state.tool == crate::state::Tool::Images {
                crate::image_view::central(ui, state, &mut actions);
                return;
            }
            if state.tool == crate::state::Tool::Assistant {
                crate::assistant_view::central(ui, state, &mut actions);
                return;
            }
            #[cfg(feature = "audio")]
            if state.tool == crate::state::Tool::Audio {
                crate::audio_view::central(ui, state, &mut actions);
            } else {
                crate::audio_view::chat_reload_buttons(ui, state, &mut actions);
                column(ui, state, &mut actions);
            }
            #[cfg(not(feature = "audio"))]
            column(ui, state, &mut actions);
        });
    let ctx = ui.ctx().clone();
    crate::gpu_handback::confirm_images_handoff(&ctx, state, &mut actions);
    crate::view_tools::approval_modal(&ctx, state);
    crate::view_requests::request_modal(&ctx, state);
    crate::view_ribbon::help_window(&ctx, state, &mut actions);
    crate::release_all::dialog(&ctx, state, &mut actions);
    crate::update_ui::dialog(&ctx, state, &mut actions);
    #[cfg(feature = "audio")]
    crate::audio_view::confirm_modal(&ctx, state, &mut actions);
    #[cfg(feature = "audio")]
    crate::audio_book_view::clear_lines_modal(&ctx, state);
    #[cfg(feature = "audio")]
    crate::audio_gen_view::regenerate_modal(&ctx, state, &mut actions);
    if !approving && ui.input(|i| i.key_pressed(Key::Escape)) {
        match state.stop() {
            Some(action) => actions.push(action),
            None if !help_open => {
                state.ribbon_escape();
            }
            None => {}
        }
    }
    apply_resets(ui, &mut state.pane_widths, &mut state.pane_reset);
    // "Expand all" / "Collapse all" apply once; afterwards each block keeps its own state.
    state.ribbon.tools_open = None;
    actions
}

/// The resizable history panel on the left and the settings panel on the right. Either can
/// be hidden; a hidden panel slides away.
fn side_panels(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    if state.tool == crate::state::Tool::Images {
        crate::image_view::left_panel(ui, state, actions);
        let mut side = state.show_side;
        let mut width = state.pane_widths.images_side;
        right_pane(
            ui,
            "images-side",
            theme::CENTER_MIN,
            crate::prefs::RIGHT_EDGES,
            &mut width,
            &mut side,
            |ui| {
                crate::image_side::side_panel(ui, state, actions);
            },
        );
        state.pane_widths.images_side = width;
        state.show_side = side;
        return;
    }
    #[cfg(feature = "audio")]
    if state.tool == crate::state::Tool::Audio {
        let (lo, hi) = (theme::AUDIO_LEFT_MIN, theme::AUDIO_LEFT_MAX);
        let shown = egui::Panel::left("audio-controls")
            .default_size(PaneWidths::open_width(
                state.pane_widths.audio_left,
                lo,
                hi,
                theme::LEFT_WIDTH,
            ))
            .size_range(lo..=hi)
            .frame(theme::panel_frame(ui))
            .show(ui, |ui| crate::audio_left::left_panel(ui, state, actions));
        let width = shown.response.rect.width();
        let slot = &mut state.pane_widths.audio_left;
        remember_width(ui, slot, theme::LEFT_WIDTH, width);
        let mut side = state.show_side;
        let mut width = state.pane_widths.audio_side;
        right_pane(
            ui,
            "audio-side",
            theme::CENTER_MIN,
            crate::prefs::RIGHT_EDGES,
            &mut width,
            &mut side,
            |ui| {
                crate::audio_side::side_panel(ui, state, actions);
            },
        );
        state.pane_widths.audio_side = width;
        state.show_side = side;
        return;
    }
    if state.tool == crate::state::Tool::Assistant {
        crate::assistant_view::chat_panel(ui, state, |ui, state| {
            crate::assistant_view::foot(ui, state, actions);
            // The saved chats take the conversation's place while History is on.
            if state.closet_shows() {
                crate::avatar_closet_panel::closet(ui, state, actions);
                return;
            }
            if state.avatar.history_open {
                crate::view_chats::chats_panel(ui, state, actions);
                return;
            }
            #[cfg(feature = "audio")]
            crate::audio_view::chat_reload_buttons(ui, state, actions);
            feed_column(ui, state, actions);
        });
        let mut side = state.show_side;
        let mut width = state.pane_widths.assistant_side;
        right_pane(
            ui,
            "assistant-side",
            theme::CHARACTER_MIN,
            0.0,
            &mut width,
            &mut side,
            |ui| {
                crate::view_side::side_panel(ui, state, actions);
            },
        );
        state.pane_widths.assistant_side = width;
        state.show_side = side;
        if side && state.avatar.personas.open {
            egui::Panel::right("assistant-personality")
                .exact_size(theme::RIGHT_MIN)
                .frame(theme::panel_frame(ui))
                .show(ui, |ui| crate::avatar_personality::pane(ui, state));
        }
        return;
    }
    let mut chats = state.show_chats;
    let (lo, hi) = (theme::SIDE_MIN, theme::SIDE_MAX);
    let shown = egui::Panel::left("chats")
        .default_size(PaneWidths::open_width(
            state.pane_widths.chats,
            lo,
            hi,
            theme::LEFT_WIDTH,
        ))
        .size_range(lo..=hi)
        .frame(theme::panel_frame(ui))
        .show_collapsible(ui, &mut chats, |ui| {
            crate::view_chats::chats_panel(ui, state, actions);
        });
    if let Some(shown) = shown
        && chats
    {
        let slot = &mut state.pane_widths.chats;
        remember_width(ui, slot, theme::LEFT_WIDTH, shown.response.rect.width());
    }
    state.show_chats = chats;
    let mut side = state.show_side;
    let mut width = state.pane_widths.chat_side;
    right_pane(
        ui,
        "side",
        theme::CENTER_MIN,
        0.0,
        &mut width,
        &mut side,
        |ui| {
            crate::view_side::side_panel(ui, state, actions);
        },
    );
    state.pane_widths.chat_side = width;
    state.show_side = side;
}

/// The status bar: its parts in small muted text, split by faint dots instead of bars.
/// The VRAM text for the right end of the status bar.
fn vram_status(state: &mut GuiState) -> Option<String> {
    #[cfg(feature = "audio")]
    let (loaded, idle) = (
        state.audio.loaded_model.is_some(),
        state.audio.loaded_model.is_none() && !state.audio.busy,
    );
    #[cfg(not(feature = "audio"))]
    let (loaded, idle) = (false, true);
    state.vram.text(loaded, idle)
}

fn status_line(
    ui: &mut egui::Ui,
    text: &str,
    right: Option<&str>,
    state: &mut GuiState,
    actions: &mut Vec<Action>,
) {
    let dot = theme::colors(ui).muted.gamma_multiply(0.6);
    // Text-high rows, not control-high: the bar stays as slim as a single label.
    ui.spacing_mut().interact_size.y = theme::TEXT_SMALL + 4.0;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::SP2;
        for (i, part) in text.split("  |  ").enumerate() {
            if i > 0 {
                let (rect, _) = ui.allocate_exact_size(egui::vec2(4.0, 12.0), egui::Sense::hover());
                ui.painter().circle_filled(rect.center(), 1.5, dot);
            }
            ui.label(theme::muted(ui, part));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            view_hf::hf_chip(ui, state, actions);
            if let Some(right) = right {
                ui.label(theme::muted(ui, right))
                    .on_hover_text("GPU memory held by Chat's engine and by Audio's models");
            }
        });
    });
}

fn center_left_id() -> egui::Id {
    egui::Id::unique("slimllm-center-left")
}

/// How far right of the bar's left edge the feed and input box start (one frame behind); the
/// Chat / View / Help tabs line up with them.
pub(crate) fn center_indent(ui: &egui::Ui) -> f32 {
    let from = ui.ctx().data(|d| d.get_temp::<f32>(center_left_id()));
    from.map_or(0.0, |x| (x - ui.max_rect().left()).max(0.0))
        .min(ui.available_width() * 0.5)
}

/// Where the feed and input box start, for the top bar (one frame behind).
pub(crate) fn remember_center_left(ctx: &egui::Context, x: f32) {
    let before = ctx.data(|d| d.get_temp::<f32>(center_left_id()));
    ctx.data_mut(|d| d.insert_temp(center_left_id(), x));
    if before.is_none_or(|b| (b - x).abs() > 0.5) {
        ctx.request_repaint();
    }
}

/// The middle: a column using all the space between the side panels (minus margins), with the input box pinned under the feed.
fn column(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let space = ui.available_rect_before_wrap();
    let width = (space.width() - 2.0 * theme::SP4).max(0.0);
    let rect = Rect::from_center_size(space.center(), egui::vec2(width, space.height()));
    ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
        input_panel(ui, state, actions, 0.0);
        let inset = crate::view_input::side_inset(width);
        // The ribbon tabs start at the left edge of the center area (where the gauge is).
        remember_center_left(ui.ctx(), rect.left());
        egui::CentralPanel::default()
            .frame(Frame::NONE.inner_margin(egui::Margin::symmetric(inset as i8, 0)))
            .show(ui, |ui| crate::view_feed::feed(ui, state, actions));
    });
}

/// The message box, pinned to the bottom of `ui` with `side` points free left and right.
pub(crate) fn input_panel(
    ui: &mut egui::Ui,
    state: &mut GuiState,
    actions: &mut Vec<Action>,
    side: f32,
) {
    egui::Panel::bottom("input")
        .frame(Frame::NONE.inner_margin(egui::Margin::symmetric(side as i8, theme::SP3 as i8)))
        .show_separator_line(false)
        .resizable(false)
        .show(ui, |ui| crate::view_input::input_area(ui, state, actions));
}

/// The conversation alone: in the Assistant tab the message box is under the character.
fn feed_column(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    remember_center_left(
        ui.ctx(),
        ui.available_rect_before_wrap().left() + theme::SP4,
    );
    egui::CentralPanel::default()
        .frame(
            Frame::NONE.inner_margin(egui::Margin::symmetric(theme::SP4 as i8, theme::SP3 as i8)),
        )
        .show(ui, |ui| crate::view_feed::feed(ui, state, actions));
}

#[cfg(test)]
#[path = "view_tests.rs"]
pub(crate) mod tests;
