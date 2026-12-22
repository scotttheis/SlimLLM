//! The About window (laid out from the owner's About sheet, docs/ABOUT.md): everything
//! centered, top to bottom: icon, name, version, build date, tagline, designer, license,
//! credits, GitHub, buttons and the privacy note. The license and third-party notices are
//! built into the app, so they open without a connection.

use std::sync::{Arc, OnceLock};

use eframe::egui::{self, Button, Color32, Id, RichText, Sense, vec2};

use slimllm_core::app_info::{
    GITHUB_URL, LICENSE_TEXT, NOTICES_TEXT, REPORT_URL, SUPPORT_URL, VERSION, build_date, info_text,
};

use crate::hub_state::HubAction;
use crate::state::{Action, GuiState};
use crate::theme;
use crate::view_dialog::modal;

const WIDTH: f32 = 340.0;
const BUTTON_WIDTH: f32 = 156.0;
const BUTTON_HEIGHT: f32 = 30.0;
const BUTTON_GAP: f32 = 8.0;
const LOGO_SIZE: f32 = 80.0;
/// Seconds the Copy info button reads "Copied".
const COPIED_SECONDS: f64 = 2.0;

/// Which page of About is showing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Main,
    License,
    Notices,
}

/// About's own state while it is open.
#[derive(Debug, Default)]
pub struct AboutState {
    page: Page,
    copied_at: Option<f64>,
    /// The graphics card's line for Copy info, read once in the background.
    gpu: Option<Arc<OnceLock<String>>>,
}

/// Draws About. Returns false once the person has closed it.
pub(crate) fn show(ctx: &egui::Context, state: &mut GuiState, actions: &mut Vec<Action>) -> bool {
    // A newer version was found: its own card takes over.
    if state.update.shown() {
        return false;
    }
    let escape = ctx.input(|i| i.key_pressed(egui::Key::Escape));
    let mut close = false;
    let shown = modal(ctx, Id::unique("slimllm-about")).show(ctx, |ui| {
        ui.set_width(WIDTH);
        ui.vertical_centered(|ui| match state.ribbon.about.page {
            Page::Main => close = main_page(ui, state, actions),
            Page::License => text_page(ui, &mut state.ribbon.about, "License", LICENSE_TEXT),
            Page::Notices => text_page(
                ui,
                &mut state.ribbon.about,
                "Third-party notices",
                NOTICES_TEXT,
            ),
        });
    });
    close |= shown.backdrop_response.clicked();
    if escape {
        // On a text page Escape goes back first.
        if state.ribbon.about.page == Page::Main {
            close = true;
        } else {
            state.ribbon.about.page = Page::Main;
        }
    }
    !close
}

/// The first page. Returns true when Close was pressed.
fn main_page(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) -> bool {
    let muted = theme::colors(ui).muted;
    logo(ui);
    ui.add_space(theme::SP2);
    ui.label(RichText::new("SlimLLM").size(24.0).strong());
    ui.label(format!("Version {VERSION}"));
    if let Some(built) = build_date() {
        ui.label(RichText::new(format!("Built {built}")).small().color(muted));
    }
    ui.add_space(theme::SP3);
    ui.label(
        "Local AI on your own PC: chat, voice, audiobooks and pictures in one app. It \
         replaces Ollama, LM Studio and text-generation-webui, and your other programs can use its models.",
    );
    ui.add_space(theme::SP3);
    ui.label(RichText::new("Designed by Scott Theis").strong());
    ui.add_space(theme::SP3);
    let pill = Button::new(RichText::new("Free and open source · MIT License").small())
        .corner_radius(255.0);
    if ui.add(pill).on_hover_text("Read the license").clicked() {
        state.ribbon.about.page = Page::License;
    }
    ui.add_space(theme::SP2);
    if ui.link("Third-party notices").clicked() {
        state.ribbon.about.page = Page::Notices;
    }
    ui.label(RichText::new("Built with the help of AI").color(muted));
    if ui.link("github.com/scotttheis/SlimLLM").clicked() {
        open(actions, GITHUB_URL);
    }
    ui.add_space(theme::SP3);
    buttons(ui, state, actions);
    if let Some(note) = &state.update.checked {
        ui.label(RichText::new(note.as_str()).small().color(muted));
    }
    ui.add_space(theme::SP3);
    details(ui, state, muted);
    ui.add_space(theme::SP3);
    ui.label(
        RichText::new(
            "No tracking. Your chats, pictures and recordings stay on this PC unless you use \
             Internet, remote access or an outside tool.",
        )
        .small()
        .color(muted),
    );
    ui.add_space(theme::SP2);
    ui.button("Close").clicked()
}

fn buttons(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let report = |ui: &mut egui::Ui, actions: &mut Vec<Action>| {
        if wide_button(ui, "Report a problem")
            .on_hover_text("Opens a report form on GitHub in your browser.")
            .clicked()
        {
            open(actions, REPORT_URL);
        }
    };
    // With the update check turned off in the settings there is nothing to ask.
    if state.ribbon.updates_on {
        button_pair(ui, |ui| {
            if wide_button(ui, "Check for updates")
                .on_hover_text("Ask GitHub now whether a newer version is out.")
                .clicked()
            {
                state.update.checked = Some("Checking…".to_owned());
                actions.push(Action::CheckForUpdates);
            }
            report(ui, actions);
        });
    } else {
        report(ui, actions);
    }
    let gpu = state
        .ribbon
        .about
        .gpu
        .get_or_insert_with(read_gpu)
        .get()
        .cloned();
    let now = ui.input(|i| i.time);
    let copied = state
        .ribbon
        .about
        .copied_at
        .is_some_and(|at| now - at < COPIED_SECONDS);
    button_pair(ui, |ui| {
        let label = if copied { "Copied" } else { "Copy info" };
        if wide_button(ui, label)
            .on_hover_text("Copy the version and computer details, for a bug report.")
            .clicked()
        {
            ui.ctx().copy_text(info_text(gpu.as_deref()));
            state.ribbon.about.copied_at = Some(now);
        }
        if wide_button(ui, "Support Me")
            .on_hover_text("Support the designer on Ko-fi.")
            .clicked()
        {
            open(actions, SUPPORT_URL);
        }
    });
    if copied {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(250));
    }
}

/// Where this copy's server answers and where its files are.
fn details(ui: &mut egui::Ui, state: &GuiState, muted: Color32) {
    for (label, value) in state.about_rows() {
        if label != "Version" {
            ui.label(
                RichText::new(format!("{label}: {value}"))
                    .small()
                    .color(muted),
            );
        }
    }
}

fn open(actions: &mut Vec<Action>, url: &str) {
    actions.push(Action::Hub(HubAction::OpenUrl(url.to_owned())));
}

/// Two equal buttons side by side, centered.
fn button_pair(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui)) {
    ui.allocate_ui_with_layout(
        vec2(2.0 * BUTTON_WIDTH + BUTTON_GAP, BUTTON_HEIGHT),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = BUTTON_GAP;
            add(ui);
        },
    );
}

fn wide_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add_sized([BUTTON_WIDTH, BUTTON_HEIGHT], Button::new(text))
}

/// The app icon, drawn once and kept in egui's memory.
fn logo(ui: &mut egui::Ui) {
    let id = Id::unique("about-app-icon");
    let ctx = ui.ctx().clone();
    let texture = ctx
        .data(|d| d.get_temp::<egui::TextureHandle>(id))
        .unwrap_or_else(|| {
            let icon = crate::app_icon::icon();
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [icon.width as usize, icon.height as usize],
                &icon.rgba,
            );
            let texture = ctx.load_texture("about-app-icon", image, egui::TextureOptions::LINEAR);
            ctx.data_mut(|d| d.insert_temp(id, texture.clone()));
            texture
        });
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(LOGO_SIZE), Sense::hover());
    let whole = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0));
    ui.painter()
        .image(texture.id(), rect, whole, Color32::WHITE);
}

fn text_page(ui: &mut egui::Ui, about: &mut AboutState, title: &str, text: &str) {
    ui.label(theme::title(title));
    ui.add_space(theme::SP2);
    egui::ScrollArea::vertical()
        .max_height(360.0)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                ui.label(RichText::new(text).small());
            });
        });
    ui.add_space(theme::SP2);
    if ui.button("Back").clicked() {
        about.page = Page::Main;
    }
}

/// Asks for the graphics card in the background, so the window never waits for it.
fn read_gpu() -> Arc<OnceLock<String>> {
    let slot = Arc::new(OnceLock::new());
    let filled = Arc::clone(&slot);
    std::thread::spawn(move || {
        let _ = filled.set(slimllm_core::app_info::gpu());
    });
    slot
}
