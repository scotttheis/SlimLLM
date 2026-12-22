use std::path::PathBuf;

use slimllm_image::ops_types::{State as ImageStatusState, Status};
use slimllm_image::store_types::{Conversation, Turn, TurnKind, TurnResult, TurnStatus};
use slimllm_image::{Size, store_types::FORMAT_VERSION};

use crate::image_state::ImageState;

fn ready_state() -> ImageState {
    ImageState {
        enabled: true,
        ..ImageState::default()
    }
}

fn turn(id: &str, status: TurnStatus) -> Turn {
    let result = (status == TurnStatus::Done).then(|| TurnResult {
        file: format!("{id}.png"),
        width: 64,
        height: 64,
        sha256: "hash".into(),
    });
    Turn {
        id: id.into(),
        kind: TurnKind::Create,
        prompt: "previous picture".into(),
        created: String::new(),
        inputs: Vec::new(),
        size: Size {
            width: 64,
            height: 64,
        },
        status,
        error: None,
        result,
        made_with: None,
        memory: Vec::new(),
        sent: None,
        copy: None,
    }
}

fn conversation(turns: Vec<Turn>) -> Conversation {
    Conversation {
        removed_up_to: 0,
        format_version: FORMAT_VERSION,
        revision: 1,
        id: "conversation-1".into(),
        title: "Picture".into(),
        created: String::new(),
        updated: String::new(),
        turns,
    }
}

#[test]
fn attach_allows_three_pictures_and_rejects_a_fourth() {
    let mut state = ready_state();
    for index in 0..3 {
        state.attach(PathBuf::from(format!("{index}.png"))).unwrap();
    }

    assert_eq!(state.attached.len(), 3);
    assert_eq!(
        state.attach(PathBuf::from("fourth.png")),
        Err("At most 3 pictures.")
    );
    state.remove_attached(1);
    assert_eq!(state.attached.len(), 2);
    state.remove_attached(9);
    assert_eq!(state.attached.len(), 2);
}

#[test]
fn can_send_requires_text_an_idle_status_and_readiness() {
    let mut state = ready_state();
    assert!(!state.can_send());

    state.input = "  \t\n".into();
    assert!(!state.can_send());

    state.input = "draw a mountain".into();
    assert!(state.can_send());
    state.status = Status {
        state: ImageStatusState::Working,
        ..Status::default()
    };
    assert!(!state.can_send());
    state.status.state = ImageStatusState::Releasing;
    assert!(!state.can_send());
    state.status.state = ImageStatusState::Idle;
    state.enabled = false;
    assert!(!state.can_send());
}

#[test]
fn take_request_trims_text_and_uses_the_latest_done_base_only_without_attachments() {
    let mut state = ready_state();
    state.current = Some(conversation(vec![
        turn("t0001", TurnStatus::Done),
        turn("t0002", TurnStatus::Stopped),
    ]));
    state.input = "  edit the sky  ".into();
    state.size = Some(Size {
        width: 512,
        height: 512,
    });

    let request = state.take_request().unwrap();
    assert_eq!(request.conversation.as_deref(), Some("conversation-1"));
    assert_eq!(request.prompt, "edit the sky");
    assert_eq!(request.base.as_deref(), Some("t0001"));
    assert!(request.attach.is_empty());
    assert_eq!(request.size, state.size);
    assert!(state.input.is_empty());

    state.input = "use these references".into();
    state.attach(PathBuf::from("reference.png")).unwrap();
    let request = state.take_request().unwrap();
    assert_eq!(request.base, None);
    assert_eq!(request.attach, vec![PathBuf::from("reference.png")]);
}

#[test]
fn new_conversation_clears_the_current_draft_and_attachments() {
    let mut state = ready_state();
    state.current = Some(conversation(Vec::new()));
    state.input = "unfinished prompt".into();
    state.attached.push(PathBuf::from("reference.png"));
    state.error = Some("old error".into());
    state.notice = Some("old notice".into());

    state.new_conversation();

    assert!(state.current.is_none());
    assert!(state.input.is_empty());
    assert!(state.attached.is_empty());
    assert!(state.error.is_none());
    assert!(state.notice.is_none());
}

#[cfg(feature = "audio")]
#[test]
fn selecting_images_saves_and_restores_the_images_preference() {
    use crate::prefs::Prefs;
    use crate::state::{GuiState, Tool};

    let data_dir = tempfile::tempdir().unwrap();
    let settings = slimllm_core::client::ClientSettings {
        base_url: "http://localhost".into(),
        api_key: None,
        model: None,
    };
    let mut state = GuiState::new(settings);
    state.select_tool(Tool::Images);

    let context = eframe::egui::Context::default();
    let prefs = Prefs::capture(&state, &context);
    assert_eq!(prefs.tool, "images");
    prefs.save(data_dir.path());

    let mut restored = GuiState::new(state.settings.clone());
    Prefs::load(data_dir.path()).apply(&mut restored, &context);
    assert_eq!(restored.tool, Tool::Images);
}

#[test]
fn start_from_scratch_drops_the_base_for_one_message() {
    let mut state = ready_state();
    state.current = Some(conversation(vec![turn("t0001", TurnStatus::Done)]));
    assert!(state.remembers());
    state.input = "a car".into();
    state.start_fresh = true;
    let request = state.take_request().unwrap();
    assert!(request.fresh);
    assert_eq!(request.base, None);
    assert!(!state.start_fresh && state.last_fresh);

    state.input = "make it red".into();
    let request = state.take_request().unwrap();
    assert!(!request.fresh);
    assert_eq!(request.base.as_deref(), Some("t0001"));

    state.new_conversation();
    assert!(!state.remembers());
}
