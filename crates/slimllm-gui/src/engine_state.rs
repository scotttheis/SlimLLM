//! What the window knows about starting this PC's engine (`backend_engine.rs` does it).

use crate::state::GuiState;

#[derive(Debug, Default)]
pub struct EngineState {
    /// The engine is on this PC and the app starts it when needed.
    pub managed: bool,
    /// A start is running.
    pub starting: bool,
    /// Why the last start failed, with the engine log's path. Shown with a Retry button.
    pub failure: Option<String>,
}

/// A report about the engine.
#[derive(Debug)]
pub enum EngineEvent {
    /// It answers.
    Up,
    /// It does not answer, and no start was made now.
    Away,
    Starting,
    Started,
    Failed(String),
}

/// True when a request failed because nothing answered at the engine's address.
fn unreachable(error: &str) -> bool {
    error.contains("cannot reach the engine")
}

impl GuiState {
    pub(crate) fn on_engine(&mut self, event: &EngineEvent) {
        self.engine.starting = matches!(event, EngineEvent::Starting);
        match event {
            EngineEvent::Up => self.engine.failure = None,
            EngineEvent::Away | EngineEvent::Starting => {
                // Whatever was loaded went away with the engine.
                for model in &mut self.model_list.models {
                    model.status = Some("unloaded".into());
                }
                if self.model_status.is_some() {
                    self.model_status = Some("unloaded".into());
                }
                if matches!(event, EngineEvent::Starting) {
                    self.engine.failure = None;
                }
            }
            EngineEvent::Started => {
                self.engine.failure = None;
                self.model_list.error = None;
                if self.model_list.op_error.as_deref().is_some_and(unreachable) {
                    self.model_list.op_error = None;
                }
            }
            EngineEvent::Failed(error) => {
                self.hub.load_when_done = None;
                self.engine.failure = Some(format!("Could not start the engine: {error}"));
            }
        }
    }

    /// The model error to show on the right. When the app keeps the engine up, a background
    /// list read that found nobody there is not news; a request the user made still is.
    pub(crate) fn visible_model_error(&self) -> Option<&str> {
        self.model_list
            .op_error
            .as_deref()
            .or_else(|| self.visible_model_list_error())
    }

    pub(crate) fn visible_model_list_error(&self) -> Option<&str> {
        self.model_list
            .error
            .as_deref()
            .filter(|error| !(self.engine.managed && unreachable(error)))
    }
}
