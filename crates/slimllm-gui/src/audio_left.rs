//! Audio's left bar, laid out like the Audiobook Maker: book drop zone and Open, Generate,
//! transport, regenerate and generation pause, progress; the lower part (book name, export,
//! live stream, pauses) is in `audio_left_export`. Anything drawn here is NOT in the top bar.

use eframe::egui::{self, Align2, Sense, Stroke, vec2};

use crate::audio_book::BookAction;
use crate::audio_book_view::{open_id, paste_text_id};
use crate::audio_gen_view::{
    generate_button_id, progress_color, progress_id, transport_button_id, transport_status_id,
};
use crate::audio_metal::{Icon, Metal, Tone, metal_button};
use crate::state::{Action, GuiState};
use crate::theme::{self, Mode};

/// Which generate button started the run now going (view memory only), so that one stays lit.
fn started_id() -> egui::Id {
    egui::Id::unique("audio-generate-started")
}

/// `Active` for the generate button `which` while the run it started is going.
fn run_mode(ui: &egui::Ui, state: &GuiState, which: &'static str) -> Mode {
    use slimllm_audio::worker::GenState;
    let running = matches!(
        state.audio.generation.phase,
        GenState::Preparing | GenState::Processing
    );
    let started = ui.ctx().data(|d| d.get_temp::<&'static str>(started_id()));
    if running && started == Some(which) {
        Mode::Active
    } else {
        Mode::Idle
    }
}

fn remember_start(ui: &egui::Ui, which: &'static str) {
    ui.ctx().data_mut(|d| d.insert_temp(started_id(), which));
}

const DROP_TEXT: &str = "Drop a text file or EPUB here\n(or use the button below)";

pub fn left_panel(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = theme::SP2;
            book_section(ui, state, actions);
            ui.add_space(theme::SP2);
            generate_section(ui, state, actions);
            ui.add_space(theme::SP2);
            transport_section(ui, state, actions);
            ui.add_space(theme::SP2);
            generation_section(ui, state, actions);
            crate::audio_left_export::lower_section(ui, state, actions);
        });
}

fn book_section(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let hovering = ui.input(|input| !input.raw.hovered_files.is_empty());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 70.0), Sense::hover());
    let colors = theme::colors(ui);
    let (edge, fill) = if hovering {
        (colors.accent, colors.accent.gamma_multiply(0.08))
    } else {
        (colors.border_strong, colors.canvas)
    };
    let radius = f32::from(theme::RADIUS_MENU);
    ui.painter().rect_filled(rect, radius, fill);
    dashed_outline(
        ui.painter(),
        rect.shrink(0.5),
        radius,
        Stroke::new(1.2, edge),
    );
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        DROP_TEXT,
        egui::FontId::proportional(theme::TEXT_SMALL + 1.0),
        colors.muted,
    );
    let idle = !state.audio.book.importing;
    let open = metal_button(
        ui,
        Metal::new("Open Text / EPUB", Tone::Grey, Icon::None).size(vec2(0.0, 32.0)),
        idle,
    );
    ui.interact(open.rect, open_id(), Sense::hover());
    if open.clicked() {
        actions.push(state.audio.book.request_import(BookAction::OpenDialog));
    }
    let paste = metal_button(
        ui,
        Metal::new("Paste Text", Tone::Grey, Icon::None).size(vec2(0.0, 32.0)),
        idle,
    );
    ui.interact(paste.rect, paste_text_id(), Sense::hover());
    if paste.clicked() {
        actions.push(state.audio.book.request_import(BookAction::PasteClipboard));
    }
}

/// A dashed rounded rectangle: the usual "drop files here" outline.
fn dashed_outline(painter: &egui::Painter, rect: egui::Rect, radius: f32, stroke: Stroke) {
    let r = radius.min(rect.width() / 2.0).min(rect.height() / 2.0);
    let corners = [
        (rect.right_top() + vec2(-r, r), -90.0_f32),
        (rect.right_bottom() + vec2(-r, -r), 0.0),
        (rect.left_bottom() + vec2(r, -r), 90.0),
        (rect.left_top() + vec2(r, r), 180.0),
    ];
    let mut path = vec![rect.left_top() + vec2(r, 0.0)];
    for (center, start) in corners {
        for step in 0..=6 {
            let angle = (start + step as f32 * 15.0).to_radians();
            path.push(center + vec2(r * angle.cos(), r * angle.sin()));
        }
    }
    path.push(rect.left_top() + vec2(r, 0.0));
    painter.extend(egui::Shape::dashed_line(&path, stroke, 5.0, 4.0));
}

fn generate_section(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let ready = state.audio.loaded_model.is_some()
        && state.audio.book.session.is_some()
        && !state.audio.busy;
    let flags = state.audio.generation.buttons(
        !state.audio.book.selection.is_empty(),
        ready,
        state.audio.generation.exporting(),
    );
    let all = metal_button(
        ui,
        Metal::new("Generate All", Tone::Blue, Icon::GenerateAll)
            .size(vec2(0.0, 42.0))
            .mode(run_mode(ui, state, "all")),
        flags.generate_all,
    )
    .on_disabled_hover_text("Load an Audio model and open a book first");
    ui.interact(all.rect, generate_button_id("Generate All"), Sense::hover());
    if all.clicked()
        && let Some(action) = state.audio.request_generate_all()
    {
        remember_start(ui, "all");
        actions.push(action);
    }
    let line = metal_button(
        ui,
        Metal::new("Generate Selected Line", Tone::Blue, Icon::GenerateLine)
            .size(vec2(0.0, 42.0))
            .mode(run_mode(ui, state, "line")),
        flags.generate_selected,
    )
    .on_disabled_hover_text("Select one or more lines first");
    ui.interact(
        line.rect,
        generate_button_id("Generate Selected"),
        Sense::hover(),
    );
    if line.clicked()
        && let Some(action) = state.audio.request_generate_selected()
    {
        remember_start(ui, "line");
        actions.push(action);
    }
}

fn transport_section(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let has_book = state.audio.book.session.is_some();
    let paused = state.audio.generation.playback_paused;
    let can_stop = state.audio.generating
        || state.audio.generation.worker_active()
        || state.audio.generation.playback_active
        || state.audio.generation.live_streaming;
    let playing = state.audio.generation.playback_active && !paused;
    let can_play = has_book && (!state.audio.generation.playback_active || paused);
    let play_hint = if paused { "Resume" } else { "Play" };
    let width = ((ui.available_width() - 2.0 * theme::SP3) / 3.0).max(48.0);
    let size = vec2(width, 40.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::SP3;
        let play = metal_button(
            ui,
            Metal::new("", Tone::Green, Icon::Play)
                .size(size)
                .mode(if playing { Mode::Active } else { Mode::Idle }),
            can_play,
        )
        .on_hover_text(play_hint)
        .on_disabled_hover_text(if has_book {
            "Already playing"
        } else {
            "Open a book first"
        });
        ui.interact(play.rect, transport_button_id("Play"), Sense::hover());
        if play.clicked()
            && let Some(action) = state.audio.request_play()
        {
            actions.push(action);
        }
        // The key keeps its pause shape; while paused it stays lit, so it reads as held down.
        let hint = if paused { "Resume" } else { "Pause" };
        let pause = metal_button(
            ui,
            Metal::new("", Tone::Gold, Icon::Pause)
                .size(size)
                .mode(if paused { Mode::Paused } else { Mode::Idle }),
            state.audio.generation.playback_active,
        )
        .on_hover_text(hint)
        .on_disabled_hover_text("Playback is not running");
        ui.interact(
            pause.rect,
            transport_button_id("Pause/Resume"),
            Sense::hover(),
        );
        if pause.clicked()
            && let Some(action) = state.audio.request_toggle_playback()
        {
            actions.push(action);
        }
        let stop = metal_button(
            ui,
            Metal::new("", Tone::Red, Icon::Stop)
                .size(size)
                .mode(if can_stop { Mode::Danger } else { Mode::Idle }),
            can_stop,
        )
        .on_hover_text("Stop")
        .on_disabled_hover_text("Nothing is playing or generating");
        ui.interact(stop.rect, transport_button_id("Stop"), Sense::hover());
        if stop.clicked()
            && let Some(action) = state.audio.request_stop()
        {
            actions.push(action);
        }
    });
    let status = ui.label(theme::muted(ui, &state.audio.generation.transport_status));
    ui.interact(status.rect, transport_status_id(), Sense::hover());
}

fn generation_section(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let ready = state.audio.loaded_model.is_some()
        && state.audio.book.session.is_some()
        && !state.audio.busy;
    let flags = state.audio.generation.buttons(
        !state.audio.book.selection.is_empty(),
        ready,
        state.audio.generation.exporting(),
    );
    let regenerate = metal_button(
        ui,
        Metal::new("Regenerate All", Tone::Grey, Icon::Regenerate)
            .size(vec2(0.0, 36.0))
            .mode(run_mode(ui, state, "regen")),
        flags.regenerate_all,
    )
    .on_disabled_hover_text(if ready {
        "Wait for generation or export to finish"
    } else {
        "Load an Audio model and open a book first"
    });
    ui.interact(
        regenerate.rect,
        generate_button_id("Regenerate All"),
        Sense::hover(),
    );
    if regenerate.clicked() {
        // Regenerate asks first (a confirmation window); the start is remembered either way.
        remember_start(ui, "regen");
        let _ = state.audio.request_regenerate_all();
    }
    let gen_paused = matches!(
        state.audio.generation.phase,
        slimllm_audio::worker::GenState::Paused
    );
    let pause = metal_button(
        ui,
        Metal::new("Pause Generation", Tone::Grey, Icon::Pause)
            .size(vec2(0.0, 34.0))
            .mode(if gen_paused { Mode::Paused } else { Mode::Idle }),
        flags.pause,
    )
    .on_disabled_hover_text("Generation is not running");
    ui.interact(pause.rect, generate_button_id("Pause"), Sense::hover());
    if pause.clicked()
        && let Some(action) = state.audio.request_pause_generation()
    {
        actions.push(action);
    }
    let resume = metal_button(
        ui,
        Metal::new("Continue Generation", Tone::Grey, Icon::Play).size(vec2(0.0, 34.0)),
        flags.continue_generation,
    )
    .on_disabled_hover_text("Generation is not paused");
    ui.interact(resume.rect, generate_button_id("Continue"), Sense::hover());
    if resume.clicked()
        && let Some(action) = state.audio.request_continue_generation()
    {
        actions.push(action);
    }
    progress_row(ui, state);
}

fn progress_row(ui: &mut egui::Ui, state: &GuiState) {
    let generation = &state.audio.generation;
    let fraction = if generation.progress_total == 0 {
        0.0
    } else {
        generation.progress_done as f32 / generation.progress_total as f32
    };
    let text = generation.progress_text();
    let shown = if text.is_empty() {
        "Idle".to_owned()
    } else {
        text
    };
    let fraction = fraction.clamp(0.0, 1.0);
    let colors = theme::colors(ui);
    // The words on the left, the percentage on the right, a thin rounded bar underneath.
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::hover());
    let painter = ui.painter();
    let small = egui::FontId::proportional(theme::TEXT_SMALL);
    painter.text(
        rect.left_top(),
        Align2::LEFT_TOP,
        shown,
        theme::medium(theme::TEXT_SMALL),
        colors.text,
    );
    if generation.progress_total > 0 {
        painter.text(
            rect.right_top(),
            Align2::RIGHT_TOP,
            format!("{:.0}%", fraction * 100.0),
            small,
            colors.muted,
        );
    }
    let track = egui::Rect::from_min_max(
        egui::pos2(rect.left(), rect.bottom() - 6.0),
        rect.right_bottom(),
    );
    painter.rect_filled(track, 3.0, colors.pressed);
    if fraction > 0.0 {
        let mut fill = track;
        fill.set_width((track.width() * fraction).max(track.height()));
        painter.rect_filled(fill, 3.0, progress_color(ui, state));
    }
    ui.interact(rect, progress_id(), Sense::hover());
}
