//! First-run choice for the large engine and model files.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use eframe::egui;

/// Asks once where downloaded engines and models should live.
pub fn choose_install_location(default: &Path) -> Result<PathBuf, String> {
    let default = default.to_path_buf();
    let fallback = default.clone();
    let selected = Arc::new(Mutex::new(None));
    let result = selected.clone();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("SlimLLM setup")
            .with_inner_size([620.0, 260.0])
            .with_min_inner_size([480.0, 230.0]),
        ..Default::default()
    };
    eframe::run_native(
        "SlimLLM setup",
        options,
        Box::new(move |_| {
            Ok(Box::new(LocationPicker {
                folder: default.to_string_lossy().into_owned(),
                default,
                selected: result,
                error: None,
            }))
        }),
    )
    .map_err(|error| format!("could not open the folder choice window: {error}"))?;
    let chosen = selected
        .lock()
        .map_err(|_| "the folder choice could not be read".to_owned())
        .map(|chosen| chosen.clone().unwrap_or(fallback))?;
    std::fs::create_dir_all(&chosen)
        .map_err(|error| format!("cannot use '{}': {error}", chosen.display()))?;
    Ok(chosen)
}

struct LocationPicker {
    folder: String,
    default: PathBuf,
    selected: Arc<Mutex<Option<PathBuf>>>,
    error: Option<String>,
}

impl eframe::App for LocationPicker {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        ui.heading("Where should SlimLLM keep its engines and models?");
        ui.add_space(10.0);
        ui.label(
            "These large downloads can use this app folder or another folder. Chats, pictures and other user data stay in your user data folder.",
            );
        ui.add_space(8.0);
        ui.label("Folder (you can type a path or browse):");
        ui.add(egui::TextEdit::singleline(&mut self.folder).desired_width(f32::INFINITY));
        if let Some(error) = &self.error {
            ui.colored_label(egui::Color32::from_rgb(190, 50, 50), error);
        }
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if ui.button("Browse…").clicked() {
                let start = PathBuf::from(self.folder.trim());
                let start = if start.is_dir() {
                    start
                } else {
                    self.default.clone()
                };
                if let Some(folder) = super::folder_dialog::pick_install_folder(&start) {
                    self.folder = folder.to_string_lossy().into_owned();
                    self.error = None;
                }
            }
            if ui.button("Yes, install it here").clicked() {
                self.choose(ui.ctx());
            }
        });
    }
}

impl LocationPicker {
    fn choose(&mut self, ctx: &egui::Context) {
        let folder = PathBuf::from(self.folder.trim());
        if folder.as_os_str().is_empty() || !folder.is_absolute() {
            self.error = Some("Enter a full folder path.".to_owned());
            return;
        }
        if folder.exists() && !folder.is_dir() {
            self.error = Some("That path is a file. Choose a folder.".to_owned());
            return;
        }
        if let Err(error) = std::fs::create_dir_all(&folder) {
            self.error = Some(format!("SlimLLM cannot use that folder: {error}"));
            return;
        }
        match self.selected.lock() {
            Ok(mut selected) => *selected = Some(folder),
            Err(_) => {
                self.error = Some("The folder choice could not be saved.".to_owned());
                return;
            }
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}
