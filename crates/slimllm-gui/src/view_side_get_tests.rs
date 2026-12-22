use eframe::egui;
use slimllm_core::client::ClientSettings;
use slimllm_core::engine::ModelEntry;
use slimllm_core::models::{Availability, Entry, Kind};
use slimllm_mcp::models_hub::GetError;

use super::GetPhase;
use crate::hub_state::{HubAction, HubReply};
use crate::models::NextStep;
use crate::state::{Action, GuiState};

const ID: &str = "chat/new";
const ENGINE: &str = "new-model";
const PAGE: &str = "https://example.invalid/new";
const MISSING: Availability = Availability::Download {
    bytes_left: 2_800_000_000,
};

fn entry(availability: Availability) -> Entry {
    Entry {
        id: ID.into(),
        kind: Kind::Chat,
        name: "New model".into(),
        about: String::new(),
        files: Vec::new(),
        licence: String::new(),
        gated: false,
        min_vram_mib: None,
        suggested: true,
        place: None,
        engine_id: Some(ENGINE.into()),
        page: Some(PAGE.into()),
        local_bytes: None,
        availability,
    }
}

fn chosen(availability: Availability) -> GuiState {
    let mut state = GuiState::new(ClientSettings {
        base_url: "http://127.0.0.1:1".into(),
        api_key: None,
        model: None,
    });
    state.hub.available = true;
    state.hub.entries = vec![entry(availability)];
    state.choose_model(ENGINE);
    state
}

fn progress(state: &mut GuiState, done: u64) {
    state.hub.on_reply(HubReply::DownloadProgress {
        id: ID.into(),
        done,
        total: 2_800_000_000,
    });
}

fn finished(state: &mut GuiState, result: Result<bool, GetError>) {
    let id = ID.into();
    state
        .hub
        .on_reply(HubReply::DownloadFinished { id, result });
}

fn listed(state: &mut GuiState, status: &str) {
    state.on_models(Ok(vec![ModelEntry {
        id: ENGINE.into(),
        status: Some(status.into()),
        size_bytes: None,
    }]));
}

fn is_get(action: &Action) -> bool {
    matches!(action, Action::Hub(HubAction::Get(id)) if id == ID)
}

fn texts(shape: &egui::Shape, found: &mut Vec<(String, egui::Pos2)>) {
    match shape {
        egui::Shape::Vec(shapes) => shapes.iter().for_each(|s| texts(s, found)),
        egui::Shape::Text(text) => found.push((
            text.galley.text().to_owned(),
            text.pos + text.galley.rect.center().to_vec2(),
        )),
        _ => {}
    }
}

/// The side panel drawn headless.
struct Panel {
    ctx: egui::Context,
    shown: Vec<(String, egui::Pos2)>,
}

impl Panel {
    fn new(state: &mut GuiState) -> Self {
        let mut panel = Self {
            ctx: egui::Context::default(),
            shown: Vec::new(),
        };
        // The first frames only settle the layout.
        panel.frame(state, Vec::new());
        panel.frame(state, Vec::new());
        panel
    }

    fn frame(&mut self, state: &mut GuiState, events: Vec<egui::Event>) -> Vec<Action> {
        let mut actions = Vec::new();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(420.0, 1200.0),
            )),
            events,
            ..Default::default()
        };
        let mut output = self.ctx.run_ui(input, |ui| {
            crate::view_side::side_panel(ui, state, &mut actions);
        });
        output.textures_delta.clear();
        self.shown.clear();
        for clipped in &output.shapes {
            texts(&clipped.shape, &mut self.shown);
        }
        actions
    }

    fn shows(&self, text: &str) -> bool {
        self.shown.iter().any(|(shown, _)| shown.contains(text))
    }

    fn click(&mut self, state: &mut GuiState, text: &str) -> Vec<Action> {
        let pos = self
            .shown
            .iter()
            .find(|(shown, _)| shown == text)
            .unwrap_or_else(|| panic!("no {text:?} in {:?}", self.shown))
            .1;
        let button = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mut actions = self.frame(state, vec![egui::Event::PointerMoved(pos)]);
        actions.extend(self.frame(state, vec![button(true)]));
        actions.extend(self.frame(state, vec![button(false)]));
        actions.extend(self.frame(state, Vec::new()));
        actions
    }
}

#[test]
fn load_downloads_then_loads_once() {
    let mut state = chosen(MISSING);
    let mut panel = Panel::new(&mut state);
    assert!(panel.shows("Not downloaded"), "{:?}", panel.shown);
    assert_eq!(state.next_step(), Some(NextStep::Load));
    let actions = panel.click(&mut state, "Load");
    assert!(matches!(&actions[..], [get] if is_get(get)), "{actions:?}");
    assert_eq!(state.hub.load_when_done.as_deref(), Some(ID));
    assert_eq!(state.get_phase(), Some(GetPhase::Preparing));
    assert!(state.request_load().is_none(), "asked for once");

    progress(&mut state, 1_204_000_000);
    panel.frame(&mut state, Vec::new());
    assert!(panel.shows("Downloading 43 %"), "{:?}", panel.shown);
    assert!(panel.shows("1.2 of 2.8 GB"), "{:?}", panel.shown);
    assert!(panel.shows("Stop") && !panel.shows("Unload"));
    assert!(state.load_blocked_reason().is_some());

    finished(&mut state, Ok(true));
    assert!(panel.frame(&mut state, Vec::new()).is_empty());
    assert!(panel.shows("Getting ready..."), "the engine reads it first");
    state.hub.entries = vec![entry(Availability::Ready)];
    assert!(panel.frame(&mut state, Vec::new()).is_empty());

    listed(&mut state, "unloaded");
    state.engine.starting = true;
    assert!(
        panel.frame(&mut state, Vec::new()).is_empty(),
        "engine busy"
    );
    state.engine.starting = false;
    let actions = panel.frame(&mut state, Vec::new());
    assert!(
        matches!(&actions[..], [Action::LoadModel(id)] if id == ENGINE),
        "{actions:?}"
    );
    assert!(panel.frame(&mut state, Vec::new()).is_empty(), "only once");
    state.on_model_op(true, ENGINE, Ok(()));
    panel.frame(&mut state, Vec::new());
    assert!(panel.shows("Loading..."));
    listed(&mut state, "loaded");
    assert!(panel.frame(&mut state, Vec::new()).is_empty());
    assert!(panel.shows("Loaded") && panel.shows("Unload"));
}

#[test]
fn stop_cancels_and_load_continues() {
    let mut state = chosen(MISSING);
    state.request_load().unwrap();
    progress(&mut state, 1_000_000_000);
    let mut panel = Panel::new(&mut state);
    let actions = panel.click(&mut state, "Stop");
    assert!(
        matches!(&actions[..], [Action::Hub(HubAction::Cancel(id))] if id == ID),
        "{actions:?}"
    );
    assert!(panel.shows("Stopped · Load to continue"));
    assert!(state.request_load().is_none(), "still stopping");
    finished(&mut state, Err(GetError::Cancelled));
    panel.frame(&mut state, Vec::new());
    assert!(panel.shows("Stopped · Load to continue"));
    assert!(state.request_load().is_some_and(|a| is_get(&a)));
    assert_eq!(state.get_phase(), Some(GetPhase::Preparing));
}

#[test]
fn a_failed_refresh_ends_getting_ready() {
    let mut state = chosen(MISSING);
    state.request_load().unwrap();
    finished(&mut state, Ok(true));
    state.hub.entries = vec![entry(Availability::Ready)];
    assert_eq!(state.get_phase(), Some(GetPhase::Preparing));
    state.on_models_folder(Err("engine stopped".into()));
    assert_eq!(state.get_phase(), None);
    assert!(state.load_after_get().is_none());
    assert_eq!(state.next_step(), Some(NextStep::Load));
}

#[test]
fn a_download_that_ends_after_stop_or_another_choice_does_not_load() {
    let mut state = chosen(MISSING);
    state.request_load().unwrap();
    progress(&mut state, 2_700_000_000);
    state.request_stop_get().unwrap();
    finished(&mut state, Ok(true));
    listed(&mut state, "unloaded");
    assert!(state.load_after_get().is_none());
    assert_eq!(state.hub.load_when_done, None);

    let mut state = chosen(MISSING);
    state.request_load().unwrap();
    state.choose_model("other");
    finished(&mut state, Ok(true));
    listed(&mut state, "unloaded");
    assert!(state.load_after_get().is_none());
    assert_eq!(state.settings.model.as_deref(), Some("other"));
}

#[test]
fn sign_in_opens_the_dialog_and_downloads_nothing() {
    let mut state = chosen(Availability::NeedsSignIn);
    let mut panel = Panel::new(&mut state);
    assert!(!state.hf_dialog);
    assert!(panel.click(&mut state, "Load").is_empty());
    assert!(state.hf_dialog && state.hub.hf.attention);
    assert_eq!(state.hub.load_when_done, None);
    assert!(panel.shows("sign in to Hugging Face"));
}

#[test]
fn a_space_or_network_error_is_shown_until_load_is_pressed_again() {
    let mut state = chosen(MISSING);
    state.request_load().unwrap();
    let error = "Needs 12.4 GB free on C:; 8.1 GB is free.";
    finished(&mut state, Err(GetError::Failed(error.into())));
    let mut panel = Panel::new(&mut state);
    assert!(panel.shows(error), "{:?}", panel.shown);
    assert!(panel.shows("Not downloaded"));
    panel.click(&mut state, "Load");
    assert!(!panel.shows(error));
}

#[test]
fn terms_show_a_link_to_the_page_and_load_tries_again() {
    // Found by the hub, or only reported by the download that just failed.
    let mut failed = chosen(MISSING);
    failed.request_load().unwrap();
    let (name, page) = ("New model".to_owned(), PAGE.to_owned());
    finished(&mut failed, Err(GetError::NeedsTerms { name, page }));
    let known = chosen(Availability::NeedsTerms { page: PAGE.into() });
    for mut state in [known, failed] {
        let mut panel = Panel::new(&mut state);
        assert!(panel.shows("accept its terms first"), "{:?}", panel.shown);
        let actions = panel.click(&mut state, "Open its page");
        assert!(
            matches!(&actions[..], [Action::Hub(HubAction::OpenUrl(url))] if url == PAGE),
            "{actions:?}"
        );
        assert!(state.request_load().is_some_and(|a| is_get(&a)));
    }
}

#[test]
fn sending_to_a_missing_model_keeps_the_text() {
    let mut state = chosen(MISSING);
    state.input = "hello".into();
    assert!(state.submit().is_none() && state.submit().is_none());
    assert_eq!(state.input, "hello");
    let notes = state
        .lines
        .iter()
        .filter(|l| l.text.contains("Press Load."));
    assert_eq!(notes.count(), 1);
    listed(&mut state, "unloaded");
    assert!(matches!(state.submit(), Some(Action::Send(_))));
}

#[test]
fn a_busy_engine_does_not_block_a_download() {
    let mut state = chosen(MISSING);
    assert!(state.load_blocked_reason().is_none());
    state.model_list.op_running = true;
    assert!(state.request_load().is_some_and(|a| is_get(&a)));
}
