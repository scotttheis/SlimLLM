use eframe::egui::{self, Id, RichText, Sense};

use crate::hub_state::{HfToken, HfView, HubAction};
use crate::state::{Action, GuiState};
use crate::theme;

const TOKEN_URL: &str = "https://huggingface.co/settings/tokens/new?tokenType=read";

#[derive(Clone, Debug, PartialEq, Eq)]
enum ChipState {
    Quiet,
    Connected(Option<String>),
    Attention,
}

fn chip_state(hf: &HfView) -> ChipState {
    if hf.connected {
        ChipState::Connected(hf.name.clone())
    } else if hf.attention {
        ChipState::Attention
    } else {
        ChipState::Quiet
    }
}

fn submit_connect(token: &mut String, checking: &mut bool, actions: &mut Vec<Action>) {
    if token.is_empty() || *checking {
        return;
    }
    let secret = std::mem::take(token);
    *checking = true;
    actions.push(Action::Hub(HubAction::HfConnect(HfToken::new(secret))));
}

fn disconnect(actions: &mut Vec<Action>) {
    actions.push(Action::Hub(HubAction::HfDisconnect));
}

/// The always-visible Hugging Face status chip and its small connection dialog.
pub(super) fn hf_chip(ui: &mut egui::Ui, state: &mut GuiState, actions: &mut Vec<Action>) {
    let dialog_id = ui.scope_id().with("hf-connect-dialog-open");
    let mut open = ui
        .ctx()
        .data(|data| data.get_temp::<bool>(dialog_id).unwrap_or(false));
    // Load or Get on a model that needs a sign-in asks for the dialog.
    if std::mem::take(&mut state.hf_dialog) {
        open = true;
    }

    match chip_state(&state.hub.hf) {
        ChipState::Quiet => {
            let response = ui
                .add(
                    egui::Label::new(RichText::new("Hugging Face").color(theme::colors(ui).muted))
                        .sense(Sense::click()),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand);
            if response.clicked() {
                open = true;
            }
        }
        ChipState::Connected(name) => {
            let label = match name.as_deref() {
                Some(name) if !name.is_empty() => format!("Hugging Face ✓ {name}"),
                _ => "Hugging Face ✓".to_owned(),
            };
            ui.menu_button(RichText::new(label).color(theme::colors(ui).muted), |ui| {
                if ui.button("Disconnect").clicked() {
                    disconnect(actions);
                    ui.close();
                }
            });
        }
        ChipState::Attention => {
            let colors = theme::colors(ui);
            let button = egui::Button::new(
                RichText::new("Connect to Hugging Face")
                    .strong()
                    .color(colors.signin_text),
            )
            .fill(colors.signin);
            if ui.add(button).clicked() {
                open = true;
            }
        }
    }

    ui.ctx().data_mut(|data| data.insert_temp(dialog_id, open));
    if open {
        connect_dialog(ui.ctx(), dialog_id, state, actions);
    }
}

fn connect_dialog(
    ctx: &egui::Context,
    open_id: Id,
    state: &mut GuiState,
    actions: &mut Vec<Action>,
) {
    let id = open_id.with("hf-connect-dialog");
    let token_id = id.with("token");
    let checking_id = id.with("checking");
    let failed_id = id.with("failed");

    let mut token = ctx.data(|data| data.get_temp::<String>(token_id).unwrap_or_default());
    let mut checking = ctx.data(|data| data.get_temp::<bool>(checking_id).unwrap_or(false));
    let mut failed = ctx.data(|data| data.get_temp::<String>(failed_id).unwrap_or_default());

    if state.hub.hf.connected {
        checking = false;
        failed.clear();
    } else if checking && let Some(error) = state.hub.last_error.take() {
        checking = false;
        failed = error;
    }

    let mut close = false;
    crate::view_dialog::modal(ctx, id).show(ctx, |ui| {
        ui.set_min_width(350.0);
        crate::view_dialog::heading(ui, "Connect to Hugging Face");
        ui.label("Some models ask you to sign in to Hugging Face before downloading.");
        ui.horizontal(|ui| {
            ui.label("1.");
            if ui.button("Open the token page").clicked() {
                actions.push(Action::Hub(HubAction::OpenUrl(TOKEN_URL.to_owned())));
            }
        });
        ui.horizontal(|ui| {
            ui.label("2. Create a Read token and paste it here:");
        });
        ui.add_enabled_ui(!checking, |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut token)
                    .password(true)
                    .hint_text("Read token")
                    .desired_width(f32::INFINITY),
            );
        });

        if state.hub.hf.connected {
            if let Some(name) = state.hub.hf.name.as_deref() {
                ui.label(format!("Connected as {name}"));
            }
        } else if !failed.is_empty() {
            ui.label(&failed);
        }

        ui.horizontal(|ui| {
            let connect =
                ui.add_enabled(!token.is_empty() && !checking, egui::Button::new("Connect"));
            if connect.clicked() {
                state.hub.last_error = None;
                failed.clear();
                submit_connect(&mut token, &mut checking, actions);
            }
            if checking {
                ui.spinner();
            }
        });

        let responses =
            crate::view_dialog::buttons(ui, &[("Close", crate::view_dialog::Kind::Plain)]);
        close = responses.first().is_some_and(egui::Response::clicked);
    });

    if close {
        ctx.data_mut(|data| {
            data.insert_temp(open_id, false);
            data.insert_temp(token_id, String::new());
            data.insert_temp(checking_id, false);
            data.insert_temp(failed_id, String::new());
        });
    } else {
        ctx.data_mut(|data| {
            data.insert_temp(token_id, token);
            data.insert_temp(checking_id, checking);
            data.insert_temp(failed_id, failed);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{ChipState, chip_state, disconnect, submit_connect};
    use crate::hub_state::{HfView, HubAction};
    use crate::state::Action;

    #[test]
    fn chip_state_covers_quiet_connected_and_attention() {
        assert_eq!(chip_state(&HfView::default()), ChipState::Quiet);
        assert_eq!(
            chip_state(&HfView {
                connected: true,
                name: Some("Sam".into()),
                attention: false,
            }),
            ChipState::Connected(Some("Sam".into()))
        );
        assert_eq!(
            chip_state(&HfView {
                connected: false,
                name: None,
                attention: true,
            }),
            ChipState::Attention
        );
    }

    #[test]
    fn submit_connect_sends_token_and_clears_field() {
        let mut token = "typed-test-value".to_owned();
        let mut checking = false;
        let mut actions = Vec::new();

        submit_connect(&mut token, &mut checking, &mut actions);

        assert!(token.is_empty());
        assert!(checking);
        assert_eq!(actions.len(), 1);
        match actions.pop() {
            Some(Action::Hub(HubAction::HfConnect(sent))) => {
                assert_eq!(sent.into_inner(), "typed-test-value");
            }
            _ => panic!("expected a Hugging Face connect action"),
        }
    }

    #[test]
    fn empty_or_checking_token_does_not_submit() {
        let mut actions = Vec::new();
        let mut token = String::new();
        let mut checking = false;
        submit_connect(&mut token, &mut checking, &mut actions);
        assert!(actions.is_empty());

        token = "typed-test-value".into();
        checking = true;
        submit_connect(&mut token, &mut checking, &mut actions);
        assert!(actions.is_empty());
        assert_eq!(token, "typed-test-value");
    }

    #[test]
    fn the_dialog_opens_when_a_model_needs_a_sign_in() {
        let ctx = eframe::egui::Context::default();
        let mut state = crate::view::tests::state();
        let run = |state: &mut crate::state::GuiState| {
            let mut open = false;
            let mut output = ctx.run_ui(eframe::egui::RawInput::default(), |ui| {
                super::hf_chip(ui, state, &mut Vec::new());
                let id = ui.scope_id().with("hf-connect-dialog-open");
                open = ui.ctx().data(|d| d.get_temp(id).unwrap_or(false));
            });
            output.textures_delta.clear();
            open
        };
        assert!(!run(&mut state));
        state.hf_dialog = true;
        assert!(run(&mut state));
        assert!(!state.hf_dialog, "asked once, so Close keeps it closed");
        assert!(run(&mut state));
    }

    #[test]
    fn disconnect_sends_hugging_face_disconnect() {
        let mut actions = Vec::new();
        disconnect(&mut actions);
        assert_eq!(actions.len(), 1);
        assert!(matches!(
            actions.pop(),
            Some(Action::Hub(HubAction::HfDisconnect))
        ));
    }
}
