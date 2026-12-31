//! The "a newer SlimLLM is available" card: Later, or Update and restart
//! (`slimllm_core::updates`). Nothing is downloaded until the person says yes.

use eframe::egui::{self, Id};
use slimllm_core::updates::Offer;

use crate::state::{Action, GuiState};
use crate::theme;
use crate::view_dialog::modal;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Phase {
    #[default]
    Offered,
    /// Downloading, in percent.
    Working(u8),
    Failed(String),
    /// The new files are in place; the app closes and starts again.
    Installed,
}

#[derive(Debug, Default)]
pub(crate) struct UpdateState {
    pub offer: Option<Offer>,
    pub phase: Phase,
    /// What About's "Check for updates" last found, when there is no newer version.
    pub checked: Option<String>,
}

/// What the background work reports.
#[derive(Debug)]
pub enum UpdateReply {
    Available(Offer),
    /// The answer to "Check for updates".
    Checked(Result<Option<Offer>, String>),
    Percent(u8),
    Done(Result<(), String>),
}

impl UpdateReply {
    /// For screenshots (`SLIMLLM_GUI_SHOT_UPDATE`).
    pub(crate) fn example() -> Self {
        Self::Available(Offer {
            version: "9.9.9".to_owned(),
            notes: "An example of what a release says it changed.".to_owned(),
            page: String::new(),
            url: "https://example.invalid/update.zip".to_owned(),
            bytes: 0,
            sha256: String::new(),
        })
    }
}

impl UpdateState {
    pub fn shown(&self) -> bool {
        self.offer.is_some()
    }

    pub fn on_reply(&mut self, reply: UpdateReply) {
        match reply {
            UpdateReply::Available(offer) => {
                self.offer = Some(offer);
                self.phase = Phase::Offered;
            }
            UpdateReply::Checked(Ok(Some(offer))) => {
                self.checked = None;
                self.on_reply(UpdateReply::Available(offer));
            }
            UpdateReply::Checked(Ok(None)) => {
                self.checked = Some("You have the newest version.".to_owned());
            }
            UpdateReply::Checked(Err(why)) => {
                self.checked = Some(format!("Could not check: {why}"));
            }
            UpdateReply::Percent(percent) => {
                if matches!(self.phase, Phase::Working(_)) {
                    self.phase = Phase::Working(percent);
                }
            }
            UpdateReply::Done(Ok(())) => self.phase = Phase::Installed,
            UpdateReply::Done(Err(why)) => self.phase = Phase::Failed(why),
        }
    }
}

fn download_page(ui: &mut egui::Ui, offer: &Offer) {
    if !offer.page.is_empty() {
        ui.hyperlink_to("Get it from the download page", &offer.page);
    }
}

/// Draws the card while there is an offer. "Later" drops it until the next start.
pub(crate) fn dialog(ctx: &egui::Context, state: &mut GuiState, actions: &mut Vec<Action>) {
    let Some(offer) = state.update.offer.clone() else {
        return;
    };
    let mut later = false;
    let mut install = false;
    let shown = modal(ctx, Id::unique("slimllm-update")).show(ctx, |ui| {
        ui.set_width(380.0);
        ui.label(theme::title("A newer SlimLLM is available"));
        ui.add_space(theme::SP2);
        ui.label(format!(
            "You have {}. The new one is {}.",
            env!("CARGO_PKG_VERSION"),
            offer.version
        ));
        if !offer.notes.trim().is_empty() {
            ui.add_space(theme::SP3);
            ui.label(theme::title("What's new"));
            egui::ScrollArea::vertical()
                .max_height(180.0)
                .show(ui, |ui| ui.label(offer.notes.trim()));
        }
        ui.add_space(theme::SP4);
        match &state.update.phase {
            Phase::Offered if !offer.can_install() => {
                ui.label("It cannot be installed from here on this computer.");
                download_page(ui, &offer);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    later = ui.button("Close").clicked();
                });
            }
            Phase::Offered => {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    install = ui.button("Update and restart").clicked();
                    later = ui.button("Later").clicked();
                });
            }
            Phase::Working(percent) => {
                let done = f32::from(*percent) / 100.0;
                ui.add(egui::ProgressBar::new(done).text(format!("Downloading {percent}%")));
            }
            Phase::Failed(why) => {
                ui.label(why.as_str());
                download_page(ui, &offer);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    later = ui.button("Close").clicked();
                });
            }
            Phase::Installed => {
                ui.label("Updated. Restarting…");
            }
        }
    });
    // Esc or a click outside means Later, but never stops a download half way.
    let idle = matches!(state.update.phase, Phase::Offered | Phase::Failed(_));
    if later || (idle && shown.should_close()) {
        state.update = UpdateState::default();
    } else if install {
        state.update.phase = Phase::Working(0);
        actions.push(Action::InstallUpdate(offer));
    }
}

#[cfg(test)]
#[path = "update_ui_tests.rs"]
mod tests;
