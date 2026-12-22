//! Choosing the Assistant tab's character, in the place Chat has its personality. The
//! characters are the `.vrm` files in `<data_dir>/avatars` (`slimllm_core::avatars`).

use std::path::{Path, PathBuf};

use eframe::egui::{self, Button, ComboBox};

use crate::state::{Action, GuiState};
use crate::theme;

#[derive(Debug, Default)]
pub struct AvatarPick {
    data_dir: Option<PathBuf>,
    names: Vec<String>,
    /// Kept by name (`gui_settings.json`), also while its file is missing.
    pub chosen: Option<String>,
    error: Option<String>,
}

impl AvatarPick {
    pub fn open(&mut self, data_dir: &Path) {
        self.data_dir = Some(data_dir.to_path_buf());
        self.refresh();
    }

    pub fn refresh(&mut self) {
        if let Some(dir) = &self.data_dir {
            self.names = slimllm_core::avatars::list(dir);
        }
    }

    /// Blank means none.
    pub fn choose(&mut self, name: Option<String>) {
        self.chosen = name.filter(|name| !name.trim().is_empty());
    }

    fn missing(&self) -> bool {
        let chosen = self.chosen.as_ref();
        chosen.is_some_and(|name| !self.names.contains(name))
    }

    pub(crate) fn show_folder(&mut self) {
        let Some(dir) = &self.data_dir else {
            return;
        };
        let folder = slimllm_core::avatars::folder(dir);
        let shown = std::fs::create_dir_all(&folder)
            .map_err(|error| error.to_string())
            .and_then(|()| {
                slimllm_image::folder::show_folder(&folder).map_err(|error| error.to_string())
            });
        self.error = shown
            .err()
            .map(|error| format!("Could not open the folder: {error}"));
    }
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
        std::fs::remove_file(folder.join("Kyle.vrm")).unwrap();
        pick.refresh();
        assert!(pick.missing());
        assert_eq!(pick.chosen.as_deref(), Some("Kyle"));
        pick.choose(Some(" ".into()));
        assert_eq!(pick.chosen, None);
    }
}
