//! Choosing the Assistant tab's character, in the place Chat has its personality. The
//! characters are the `.vrm` files in `<data_dir>/avatars` (`slimllm_core::avatars`).

use std::path::{Path, PathBuf};

use eframe::egui::{self, Button, ComboBox};

use crate::avatar_state::{Source, source};
use crate::state::{Action, GuiState};
use crate::theme;

#[derive(Debug, Default)]
pub struct AvatarPick {
    data_dir: Option<PathBuf>,
    names: Vec<String>,
    /// Kept by name (`gui_settings.json`), also while its file is missing.
    pub chosen: Option<String>,
    /// Its file, unless that is missing.
    source: Option<Source>,
    /// A file from outside the folder (screenshots).
    outside: Option<PathBuf>,
    error: Option<String>,
    pub personas: crate::avatar_personality::Personas,
    pub(crate) background: crate::background_show::Backgrounds,
    pub(crate) background_ui: crate::background_ui::Picking,
    /// The saved chats are shown where the conversation is.
    pub(crate) history_open: bool,
    /// The Personality group is closed.
    pub(crate) personality_folded: bool,
}

impl AvatarPick {
    pub fn open(&mut self, data_dir: &Path) {
        self.data_dir = Some(data_dir.to_path_buf());
        self.personas.open_in(data_dir);
        self.background.open_in(data_dir);
        self.refresh();
    }

    pub fn refresh(&mut self) {
        if let Some(dir) = &self.data_dir {
            self.names = slimllm_core::avatars::list(dir);
        }
        self.find();
    }

    fn find(&mut self) {
        let inside = || {
            let (dir, name) = (self.data_dir.as_ref()?, self.chosen.as_ref()?);
            slimllm_core::avatars::file(dir, name)
        };
        self.source = self.outside.clone().or_else(inside).map(source);
    }

    /// The chosen character's file.
    pub fn source(&self) -> Option<&Source> {
        self.source.as_ref()
    }

    /// Shows a name from the folder or any file, without saving that choice.
    pub fn show_once(&mut self, file_or_name: &str) {
        let path = PathBuf::from(file_or_name);
        let name = path.file_stem().and_then(|name| name.to_str());
        self.chosen = name.map(str::to_owned);
        self.outside = path.is_file().then_some(path);
        self.find();
    }

    /// Blank means none.
    pub fn choose(&mut self, name: Option<String>) {
        self.chosen = name.filter(|name| !name.trim().is_empty());
        self.outside = None;
        self.find();
    }

    fn missing(&self) -> bool {
        self.chosen.is_some() && self.source.is_none()
    }

    pub(crate) fn show_folder(&mut self) {
        let Some(dir) = &self.data_dir else {
            return;
        };
        let folder = slimllm_core::avatars::folder(dir);
        self.make_and_show(&folder);
    }

    /// The character's closet; one of its own is made when it has none.
    pub(crate) fn show_closet(&mut self) {
        let Some((vrm, _)) = &self.source else {
            return;
        };
        let folder = closet_folder(vrm);
        self.make_and_show(&folder);
    }

    fn make_and_show(&mut self, folder: &Path) {
        let shown = std::fs::create_dir_all(folder)
            .map_err(|error| error.to_string())
            .and_then(|()| {
                slimllm_image::folder::show_folder(folder).map_err(|error| error.to_string())
            });
        self.error = shown
            .err()
            .map(|error| format!("Could not open the folder: {error}"));
    }
}

/// The closet the avatar in this file has, or the one it would get.
pub(crate) fn closet_folder(vrm: &Path) -> PathBuf {
    slimllm_core::closet::folder(vrm).unwrap_or_else(|| vrm.with_extension("closet"))
}

pub(crate) fn picker(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    ui.label("Avatar");
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let folder = ui.add(Button::new("Folder")).on_hover_text(
                "Open the avatars folder. Put a character file (.vrm) in it to see it in the list.",
            );
            if folder.clicked() {
                actions.push(Action::ShowAvatarsFolder);
            }
            let mut picked = None;
            let combo = ComboBox::from_id_salt("avatar-picker")
                .width(ui.available_width())
                .truncate()
                .selected_text(state.avatar.chosen.as_deref().unwrap_or("(none)"))
                .show_ui(ui, |ui| {
                    let chosen = &state.avatar.chosen;
                    if ui.selectable_label(chosen.is_none(), "(none)").clicked() {
                        picked = Some(None);
                    }
                    for name in &state.avatar.names {
                        let selected = chosen.as_ref() == Some(name);
                        if ui.selectable_label(selected, name).clicked() {
                            picked = Some(Some(name.clone()));
                        }
                    }
                });
            // Opening the list re-reads the folder.
            if combo.response.clicked() {
                state.avatar.refresh();
            }
            if let Some(name) = picked {
                state.avatar.choose(name);
            }
        });
    });
    for line in state.avatar_view.credit() {
        let text = theme::muted(ui, &line).small();
        ui.add(egui::Label::new(text).truncate())
            .on_hover_text(line);
    }
    let avatar = &state.avatar;
    if let Some(error) = &avatar.error {
        ui.colored_label(theme::colors(ui).danger, error);
    } else if avatar.missing() {
        ui.label(theme::muted(
            ui,
            "Its file is no longer in the avatars folder.",
        ));
    } else if avatar.names.is_empty() {
        ui.label(theme::muted(
            ui,
            "No avatars yet. Press Folder and put a .vrm file in it.",
        ));
    }
}

pub(crate) fn pause_id() -> egui::Id {
    egui::Id::unique("slimllm-avatar-pause")
}

/// Stops the character's own movements.
pub(crate) fn pause(ui: &mut egui::Ui, state: &mut GuiState) {
    let there = state.avatar.source().is_some();
    let paused = &mut state.avatar_view.paused;
    let switch = ui
        .add_enabled(there, egui::Checkbox::new(paused, "Pause character"))
        .on_hover_text(
            "Stand still: no breathing, blinking or moving eyes. Uses less power. You can \
             still turn it and come closer.",
        );
    ui.interact(switch.rect, pause_id(), egui::Sense::hover());
    let mut may = !state.avatar_view.hands_off;
    let switch = ui
        .add_enabled(there, egui::Checkbox::new(&mut may, "Natural Movements"))
        .on_hover_text(
            "Ask it to wave, sit, dance, change its colours or anything else. Off: the AI only \
             talks.",
        );
    ui.interact(switch.rect, moves_id(), egui::Sense::hover());
    state.avatar_view.hands_off = !may;
}

pub(crate) fn moves_id() -> egui::Id {
    egui::Id::unique("slimllm-avatar-model-moves")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_survives_a_missing_file_and_blank_means_none() {
        let dir = tempfile::tempdir().unwrap();
        let folder = slimllm_core::avatars::folder(dir.path());
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("Kyle.vrm"), "").unwrap();
        let mut pick = AvatarPick::default();
        pick.open(dir.path());
        pick.choose(Some("Kyle".into()));
        assert!(!pick.missing());
        assert_eq!(pick.source().unwrap().0, folder.join("Kyle.vrm"));
        std::fs::remove_file(folder.join("Kyle.vrm")).unwrap();
        pick.refresh();
        assert!(pick.missing());
        assert_eq!(pick.chosen.as_deref(), Some("Kyle"));
        pick.choose(Some(" ".into()));
        assert_eq!(pick.chosen, None);
    }
}
