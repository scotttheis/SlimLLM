//! The window's side of `slimllm_core::window` (Rule 17): it tells MCP what is on screen,
//! and does what MCP asks, through the same state calls as its own buttons.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use slimllm_core::window::{Popup, PopupReply, Request, StopWhat, WindowState};
use slimllm_mcp::client::ServerRequest;
use slimllm_mcp::client::requests::FieldKind;

use crate::state::{Action, GuiState};

/// What was last written, so the file only changes when the screen does.
#[derive(Default)]
pub(crate) struct WindowLink {
    last: Option<WindowState>,
}

impl WindowLink {
    pub(crate) fn publish(&mut self, state: &GuiState, data_dir: &Path) {
        let now = state.window_state();
        if self.last.as_ref() == Some(&now) {
            return;
        }
        match slimllm_core::window::write_state(data_dir, &now) {
            Ok(()) => self.last = Some(now),
            Err(error) => tracing::warn!("cannot tell MCP about the window: {error}"),
        }
    }
}

/// An idle window draws nothing, so this wakes it when MCP leaves something. Requests left
/// for an earlier window are dropped first.
pub(crate) fn watch(data_dir: PathBuf, wake: Arc<dyn Fn() + Send + Sync>) {
    slimllm_core::window::clear_requests(&data_dir);
    let spawned = std::thread::Builder::new()
        .name("slimllm-window-requests".into())
        .spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(300));
                if slimllm_core::window::has_requests(&data_dir)
                    || slimllm_core::panes::has_view_request(&data_dir)
                {
                    wake();
                }
            }
        });
    if let Err(error) = spawned {
        tracing::warn!("cannot watch for MCP requests: {error}");
    }
}

impl GuiState {
    fn window_state(&self) -> WindowState {
        WindowState {
            pid: std::process::id(),
            tab: self.tool.preference_name().to_owned(),
            answering: self.streaming.is_some(),
            anonymous: self.anonymous,
            pictures_waiting: self.image.queue.len(),
            voice: self.voice_now(),
            popup: self.popup(),
            avatar: self.avatar_view.report(
                self.avatar.chosen.as_deref(),
                self.avatar.source().is_some(),
            ),
        }
    }

    #[cfg(feature = "voice")]
    fn voice_now(&self) -> Option<slimllm_core::window::VoiceNow> {
        self.voice
            .available
            .then(|| slimllm_core::window::VoiceNow {
                on: self.voice.is_on(),
                status: self.voice.ui.as_ref().map_or_else(
                    || "Off".to_owned(),
                    |ui| crate::voice_state::state_line(&ui.state),
                ),
                speech_paused: self.voice.speech_paused.is_some(),
            })
    }

    #[cfg(not(feature = "voice"))]
    fn voice_now(&self) -> Option<slimllm_core::window::VoiceNow> {
        None
    }

    fn popup(&self) -> Option<Popup> {
        let active = self.server_requests.active.as_ref()?;
        let mut popup = Popup {
            id: active.id,
            error: active.error.clone(),
            ..Popup::default()
        };
        match &active.request {
            ServerRequest::Sampling {
                server, request, ..
            } => {
                popup.kind = "use_model".into();
                popup.app.clone_from(server);
                popup.instructions.clone_from(&request.system);
                popup.messages = request
                    .messages
                    .iter()
                    .map(|(role, text)| format!("{role}: {text}"))
                    .collect();
            }
            ServerRequest::Elicitation { server, form, .. } => {
                popup.kind = "question".into();
                popup.app.clone_from(server);
                popup.message.clone_from(&form.message);
                popup.fields = form
                    .fields
                    .iter()
                    .map(|field| {
                        let (kind, choices) = match &field.kind {
                            FieldKind::Choice(choices) => ("choice", choices.clone()),
                            FieldKind::Number => ("number", Vec::new()),
                            FieldKind::Integer => ("integer", Vec::new()),
                            FieldKind::Boolean => ("boolean", Vec::new()),
                            _ => ("text", Vec::new()),
                        };
                        slimllm_core::window::PopupField {
                            name: field.name.clone(),
                            title: field.title.clone(),
                            kind: kind.to_owned(),
                            choices,
                            required: field.required,
                        }
                    })
                    .collect();
            }
        }
        Some(popup)
    }

    /// One request from MCP; the returned actions go to the backend like a button's.
    pub(crate) fn apply_window_request(&mut self, request: Request) -> Vec<Action> {
        match request {
            Request::Voice(change) => self.apply_voice(change),
            Request::Popup { id, reply, values } => {
                self.answer_popup(id, reply, &values);
                Vec::new()
            }
            Request::QueuePicture { prompt } => {
                vec![Action::Image(crate::image_state::ImageAction::Queue {
                    prompt,
                })]
            }
            Request::Stop { what } => self.apply_stop(what).into_iter().collect(),
            Request::Avatar(change) => {
                self.avatar_view.change(&change);
                if let Some(mood) = change.mood {
                    self.try_mood(mood);
                }
                Vec::new()
            }
            // `gui_app` knows the folder.
            Request::AvatarPicture { .. } | Request::AvatarOrder { .. } => Vec::new(),
        }
    }

    fn apply_stop(&mut self, what: StopWhat) -> Option<Action> {
        match what {
            StopWhat::Answer => self.stop(),
            StopWhat::Picture => Some(Action::Image(crate::image_state::ImageAction::Stop)),
            #[cfg(feature = "audio")]
            StopWhat::Audiobook => self.audio.request_stop(),
            #[cfg(not(feature = "audio"))]
            StopWhat::Audiobook => None,
        }
    }

    fn answer_popup(&mut self, id: u64, reply: PopupReply, values: &BTreeMap<String, String>) {
        let Some(active) = self.server_requests.active.as_mut() else {
            return;
        };
        if active.id != id {
            return;
        }
        match &active.request {
            ServerRequest::Sampling { .. } => match reply {
                PopupReply::Answer => self.answer_sampling(true),
                PopupReply::Refuse | PopupReply::Decline | PopupReply::Cancel => {
                    self.answer_sampling(false);
                }
                PopupReply::Send => {}
            },
            ServerRequest::Elicitation { form, .. } => match reply {
                PopupReply::Send => {
                    for (field, value) in form.fields.iter().zip(&mut active.values) {
                        if let Some(given) = values.get(&field.name) {
                            value.clone_from(given);
                        }
                    }
                    self.send_elicitation();
                }
                PopupReply::Decline | PopupReply::Refuse => self.reject_elicitation(true),
                PopupReply::Cancel => self.reject_elicitation(false),
                PopupReply::Answer => {}
            },
        }
    }

    #[cfg(feature = "voice")]
    fn apply_voice(&mut self, change: slimllm_core::window::VoiceChange) -> Vec<Action> {
        use slimllm_core::window::Speech;
        let mut actions = Vec::new();
        if !self.voice.available {
            return actions;
        }
        // The choices first, so turning Voice on starts with them.
        if let Some(listen) = change.listen {
            self.voice.set_listen(listen);
        }
        if let Some(speak) = change.speak {
            self.voice.set_speak(speak);
        }
        if let Some(voice) = &change.voice {
            self.voice.set_voice(voice);
        }
        if let Some(send) = change.send_automatically {
            self.voice.set_auto_send(send);
        }
        if let Some(device) = change.input_device {
            self.voice.prefs.input_device = device;
        }
        if let Some(device) = change.output_device {
            self.voice.prefs.output_device = device;
        }
        if let Some(ms) = change.pause_ms {
            self.voice.prefs.silence_ms = ms;
        }
        if let Some(on) = change.on {
            actions.extend(self.voice_switch(on));
        }
        match change.speech {
            Some(Speech::Preview) => self.voice_preview(),
            Some(Speech::Play) => self.voice_play(),
            Some(Speech::Pause) if self.voice.speech_paused.is_none() => self.voice_toggle_pause(),
            Some(Speech::Stop) => {
                self.voice_stop_speaking();
            }
            Some(Speech::Pause) | None => {}
        }
        actions
    }

    #[cfg(not(feature = "voice"))]
    fn apply_voice(&mut self, _change: slimllm_core::window::VoiceChange) -> Vec<Action> {
        Vec::new()
    }
}

#[cfg(test)]
#[path = "window_link_tests.rs"]
mod tests;
