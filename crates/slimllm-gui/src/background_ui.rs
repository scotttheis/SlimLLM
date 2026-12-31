//! The Background section of the Assistant tab's right pane.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::Duration;

use eframe::egui::{self, ComboBox};
use slimllm_core::background::{self, Background, Kind, TIMES};

use crate::folder_dialog::{pick_folder, pick_open_file};
use crate::state::GuiState;
use crate::theme;

/// What a file or folder dialog is open for.
#[derive(Clone, Copy, Debug)]
enum For {
    Picture,
    Folder,
    Time(usize),
}

/// Closed until its heading is pressed.
#[derive(Debug)]
struct Folded(bool);

impl Default for Folded {
    fn default() -> Self {
        Self(true)
    }
}

/// The section's own state.
#[derive(Debug, Default)]
pub(crate) struct Picking {
    folded: Folded,
    dialog: Option<(For, Receiver<PathBuf>)>,
}

impl Picking {
    /// Whether the group is closed, kept between runs (`gui_settings.json`).
    pub(crate) fn folded(&self) -> bool {
        self.folded.0
    }

    pub(crate) fn set_folded(&mut self, folded: bool) {
        self.folded.0 = folded;
    }
}

const EVERY: [(u32, &str); 6] = [
    (15, "15 seconds"),
    (60, "1 minute"),
    (300, "5 minutes"),
    (900, "15 minutes"),
    (3600, "1 hour"),
    (86_400, "1 day"),
];
const TIME_NAMES: [&str; 4] = [
    "Morning (5-11)",
    "Day (11-17)",
    "Evening (17-21)",
    "Night (21-5)",
];

pub(crate) fn button_id() -> egui::Id {
    egui::Id::unique("slimllm-background")
}

fn short(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    name.to_string_lossy().into_owned()
}

/// Opens a dialog beside the window; the answer is taken up when it closes.
fn ask(ui: &egui::Ui, picking: &mut Picking, what: For, start: PathBuf) {
    if picking.dialog.is_some() {
        return;
    }
    let (send, answer) = channel();
    let wake = ui.ctx().clone();
    std::thread::spawn(move || {
        let found = match what {
            For::Picture => pick_open_file(&start, &background::EXTENSIONS),
            For::Folder | For::Time(_) => pick_folder(&start),
        };
        if let Some(found) = found {
            let _ = send.send(found);
        }
        wake.request_repaint();
    });
    picking.dialog = Some((what, answer));
}

fn answered(ui: &egui::Ui, picking: &mut Picking, set: &mut Background) {
    let Some((what, answer)) = &picking.dialog else {
        return;
    };
    match answer.try_recv() {
        Ok(path) => {
            match *what {
                For::Picture => {
                    set.picture = Some(path);
                    set.show = Kind::Picture;
                }
                For::Folder => {
                    if !set.folders.contains(&path) {
                        set.folders.push(path);
                    }
                    set.show = Kind::Slideshow;
                }
                For::Time(at) => {
                    set.times.insert(TIMES[at].into(), path);
                    set.by_time = true;
                    set.show = Kind::Slideshow;
                }
            }
            picking.dialog = None;
        }
        Err(TryRecvError::Empty) => ui.ctx().request_repaint_after(Duration::from_millis(200)),
        Err(TryRecvError::Disconnected) => picking.dialog = None,
    }
}

/// The BACKGROUND group: its heading and, when open, every choice on a card.
pub(crate) fn section(ui: &mut egui::Ui, state: &mut GuiState) {
    let chosen = state.avatar.source().is_some();
    let avatar = &mut state.avatar;
    let picking = &mut avatar.background_ui;
    let mut set = avatar.background.set.clone();
    // Also while closed: a dialog opened before may answer now.
    answered(ui, picking, &mut set);
    let folded = &mut picking.folded.0;
    if crate::view_side::fold(ui, "BACKGROUND", button_id(), folded) {
        let error = avatar.background.error.as_deref();
        crate::view_side::card(ui, |ui| {
            contents(ui, picking, &mut set);
            if let Some(error) = error {
                let color = theme::colors(ui).danger;
                ui.label(
                    egui::RichText::new(error)
                        .size(theme::TEXT_SMALL)
                        .color(color),
                );
            }
            if !chosen {
                ui.label(theme::muted(ui, "Shows once an avatar is chosen."));
            }
        });
    }
    if set != avatar.background.set {
        avatar.background.choose(set);
    }
}

fn contents(ui: &mut egui::Ui, picking: &mut Picking, set: &mut Background) {
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut set.show, Kind::None, "None");
        ui.selectable_value(&mut set.show, Kind::Picture, "Picture");
        ui.selectable_value(&mut set.show, Kind::Slideshow, "Slideshow");
    });
    ui.add_space(theme::SP2);
    ui.label(theme::muted(ui, "Picture"));
    if let Some(file) = &set.picture {
        ui.label(short(file))
            .on_hover_text(file.display().to_string());
    }
    let edge = egui::Stroke::new(1.5, theme::colors(ui).accent);
    if ui
        .add(egui::Button::new("Choose picture or video").stroke(edge))
        .on_hover_text("Videos play without sound and need FFmpeg.")
        .clicked()
    {
        let start = set.picture.as_ref().and_then(|p| p.parent());
        let start = start.map(Path::to_path_buf).unwrap_or_default();
        ask(ui, picking, For::Picture, start);
    }
    ui.add_space(theme::SP2);
    slideshow(ui, picking, set);
    ui.add_space(theme::SP2);
    ui.checkbox(&mut set.drift, "Drift slowly")
        .on_hover_text("Still pictures are shown zoomed in and move gently.");
}

fn slideshow(ui: &mut egui::Ui, picking: &mut Picking, set: &mut Background) {
    ui.label(theme::muted(ui, "Slideshow folders"));
    let mut dropped = None;
    for (at, folder) in set.folders.iter().enumerate() {
        ui.horizontal(|ui| {
            if ui
                .small_button("\u{d7}")
                .on_hover_text("Leave this folder out")
                .clicked()
            {
                dropped = Some(at);
            }
            ui.label(short(folder))
                .on_hover_text(folder.display().to_string());
        });
    }
    if let Some(at) = dropped {
        set.folders.remove(at);
    }
    if ui.button("Add folder").clicked() {
        let start = set.folders.last().cloned().unwrap_or_default();
        ask(ui, picking, For::Folder, start);
    }
    ui.label("Change every");
    let now = EVERY.iter().find(|(s, _)| *s == set.every);
    let now = now.map_or_else(|| format!("{} seconds", set.every), |e| e.1.to_owned());
    ComboBox::from_id_salt("background-every")
        .width(ui.available_width())
        .selected_text(now)
        .show_ui(ui, |ui| {
            for (seconds, name) in EVERY {
                ui.selectable_value(&mut set.every, seconds, name);
            }
        });
    ui.checkbox(&mut set.by_time, "By time of day")
        .on_hover_text("A time with a folder of its own uses that one.");
    for (at, name) in TIME_NAMES.iter().enumerate() {
        ui.label(theme::muted(ui, *name));
        ui.horizontal(|ui| {
            if ui.small_button("Folder").clicked() {
                let start = set.times.get(TIMES[at]).cloned().unwrap_or_default();
                ask(ui, picking, For::Time(at), start);
            }
            match set.times.get(TIMES[at]) {
                Some(folder) => {
                    ui.label(short(folder))
                        .on_hover_text(folder.display().to_string());
                    if ui
                        .small_button("\u{d7}")
                        .on_hover_text("Use the usual folders")
                        .clicked()
                    {
                        set.times.remove(TIMES[at]);
                    }
                }
                None => {
                    ui.label(theme::muted(ui, "as usual"));
                }
            }
        });
    }
}
