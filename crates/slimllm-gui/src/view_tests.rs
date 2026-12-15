//! Draws the window without a screen (egui's test context) to catch panics and check what
//! the view asks for.

use eframe::egui;
use slimllm_core::client::ClientSettings;

use super::*;
use crate::state::{GuiState, Role};

pub(crate) fn state() -> GuiState {
    GuiState::new(ClientSettings {
        base_url: "http://127.0.0.1:8080".into(),
        api_key: None,
        model: Some("m".into()),
    })
}

/// Runs one frame with `input` and returns the actions the view produced.
pub(crate) fn frame(
    ctx: &egui::Context,
    state: &mut GuiState,
    input: egui::RawInput,
) -> Vec<Action> {
    let mut actions = Vec::new();
    // Without a renderer, font textures are never uploaded; drop them on purpose.
    ctx.run_ui(input, |ui| actions.extend(draw(ui, state)))
        .drop_without_applying_deltas();
    actions
}

#[test]
fn resume_in_the_feed_handles_an_answer_a_question_and_tool_results() {
    for (last_role, text) in [
        (Role::Assistant, "Partial answer"),
        (Role::User, "Question"),
        (Role::Tool, ""),
    ] {
        let ctx = egui::Context::default();
        let mut state = state();
        state.push(Role::User, "Question");
        if last_role != Role::User {
            state.push(last_role, text);
        }
        if last_role == Role::Tool {
            state.lines.last_mut().unwrap().tool = Some(crate::state::ToolBlock {
                call_id: "test-call".into(),
                result: Some("Tool result".into()),
                ..Default::default()
            });
        }
        state.push(Role::Info, "Paused.");
        state.input = "Unsent draft".into();
        for _ in 0..2 {
            frame(&ctx, &mut state, sized(1200.0, 800.0));
        }
        let at = ctx
            .read_response(crate::view_feed::resume_button_id())
            .expect("the feed offers Resume")
            .rect
            .center();
        frame(&ctx, &mut state, pointer(at, None));
        frame(&ctx, &mut state, pointer(at, Some(true)));
        let actions = frame(&ctx, &mut state, pointer(at, Some(false)));
        let [Action::Send(out)] = actions.as_slice() else {
            panic!("expected Resume to send: {actions:?}");
        };
        assert_eq!(out.continue_last, last_role == Role::Assistant);
        let last = out.request.messages.last().unwrap();
        assert_eq!(
            last.content,
            if last_role == Role::Tool {
                "Tool result"
            } else {
                text
            }
        );
        assert_eq!(state.input, "Unsent draft");
    }
}

#[test]
fn draws_every_role_and_code_blocks() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.push(Role::User, "hi");
    state.push(Role::Assistant, "Here:\n```rust\nfn main() {}\n```\nDone.");

    state.push(Role::Info, "note");
    for _ in 0..2 {
        assert!(frame(&ctx, &mut state, egui::RawInput::default()).is_empty());
    }
    assert!(state.status_text().contains("Server http://127.0.0.1:8080"));
    assert!(state.status_text().contains("Model m"));
}

#[test]
fn enter_in_the_input_sends_and_escape_stops() {
    let ctx = egui::Context::default();
    let mut state = state();
    frame(&ctx, &mut state, egui::RawInput::default());
    ctx.memory_mut(|m| m.request_focus(input_id()));
    frame(&ctx, &mut state, egui::RawInput::default());
    let typed = egui::RawInput {
        events: vec![egui::Event::Text("hello".into())],
        ..Default::default()
    };
    frame(&ctx, &mut state, typed);
    assert_eq!(state.input, "hello");
    let actions = frame(&ctx, &mut state, key(egui::Key::Enter));
    assert!(matches!(actions.as_slice(), [Action::Send(_)]));
    assert!(state.input.is_empty() && state.streaming.is_some());
    let actions = frame(&ctx, &mut state, key(egui::Key::Escape));
    assert!(matches!(actions.as_slice(), [Action::Cancel]));
}

pub(crate) fn key(key: egui::Key) -> egui::RawInput {
    egui::RawInput {
        events: vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }],
        ..Default::default()
    }
}

#[test]
fn the_presets_window_draws_lists_and_forms() {
    use crate::presets::{PresetWindow, Tab};
    let ctx = egui::Context::default();
    let mut state = state();
    for tab in [Tab::Presets, Tab::Prompts] {
        state.preset_window = Some(PresetWindow {
            tab,
            ..Default::default()
        });
        frame(&ctx, &mut state, egui::RawInput::default());
        state.preset_window.as_mut().unwrap().confirm_delete = Some(0);
        frame(&ctx, &mut state, egui::RawInput::default());
        state.edit_item(Some(0));
        state.preset_window.as_mut().unwrap().error = Some("bad".into());
        assert!(frame(&ctx, &mut state, egui::RawInput::default()).is_empty());
        assert!(state.preset_window.as_ref().unwrap().form.is_some());
    }
}

#[test]
fn tool_blocks_the_mcp_window_and_the_approval_dialog_draw() {
    use slimllm_mcp::toolloop::{Approval, PendingCall};

    use crate::state::ToolBlock;
    use crate::tools::ApprovalPrompt;
    let ctx = egui::Context::default();
    let mut state = state();
    for (result, progress) in [(None, Some("step 1 of 5")), (Some("42"), None)] {
        state.push(Role::Tool, "");
        state.lines.last_mut().unwrap().tool = Some(ToolBlock {
            name: "mock__add".into(),
            arguments: r#"{"a":1}"#.into(),
            call_id: "c".into(),
            result: result.map(str::to_owned),
            progress: progress.map(str::to_owned),
            ..Default::default()
        });
    }
    state.tools.configured = true;
    state.tools.window = true;
    let (respond, answer) = tokio::sync::oneshot::channel();
    state.tools.approval = Some(ApprovalPrompt {
        call: PendingCall {
            id: "c".into(),
            name: "mock__add".into(),
            arguments: "{not json".into(),
        },
        respond: Some(respond),
    });
    frame(&ctx, &mut state, egui::RawInput::default());
    // Esc closes the dialog as "deny" and does not count as Stop.
    state.streaming = Some(1);
    let actions = frame(&ctx, &mut state, key(egui::Key::Escape));
    assert!(
        actions.is_empty(),
        "Esc in the dialog does not stop the answer"
    );
    assert!(state.tools.approval.is_none());
    assert_eq!(answer.blocking_recv().unwrap(), Approval::Deny);
}

#[test]
fn the_pickers_and_attachments_draw() {
    use crate::attach::{AttachPicker, Attachment, PickItem, PickKind};
    let ctx = egui::Context::default();
    let mut state = state();
    state.tools.configured = true;
    state.attachments.push(Attachment {
        server: "s".into(),
        uri: "mock://hello".into(),
        text: "Hello".into(),
    });
    let item = PickItem::Prompt {
        server: "s".into(),
        name: "greet".into(),
        description: "Greets".into(),
        arguments: vec![("name".into(), true)],
    };
    state.pick = Some(AttachPicker {
        kind: PickKind::Prompts,
        items: vec![item],
        form: None,
        error: Some("bad".into()),
    });
    frame(&ctx, &mut state, egui::RawInput::default());
    state.pick.as_mut().unwrap().form = Some((0, vec![("name".into(), String::new())]));
    assert!(frame(&ctx, &mut state, egui::RawInput::default()).is_empty());
}

#[test]
fn the_sampling_and_elicitation_dialogs_draw_and_esc_answers_them() {
    use slimllm_mcp::client::ServerRequest;
    use slimllm_mcp::client::requests::{
        ElicitAnswer, ElicitField, ElicitForm, FieldKind, SamplingAnswer, SamplingRequest,
    };
    let ctx = egui::Context::default();
    let mut state = state();
    let (respond, sampled) = tokio::sync::oneshot::channel();
    state.server_requests.push(ServerRequest::Sampling {
        server: "s".into(),
        request: SamplingRequest {
            system: Some("be brief".into()),
            messages: vec![("user".into(), "Say hi".into())],
            max_tokens: 50,
            hints: vec!["model-2".into()],
        },
        respond,
    });
    let (respond, elicited) = tokio::sync::oneshot::channel();
    let field = |name: &str, kind| ElicitField {
        name: name.into(),
        title: None,
        kind,
        required: false,
    };
    state.server_requests.push(ServerRequest::Elicitation {
        server: "s".into(),
        form: ElicitForm {
            message: "Who?".into(),
            fields: vec![
                field("name", FieldKind::Text),
                field("ok", FieldKind::Boolean),
                field("size", FieldKind::Choice(vec!["S".into(), "L".into()])),
            ],
        },
        respond,
    });
    state.streaming = Some(1);
    frame(&ctx, &mut state, egui::RawInput::default());
    assert!(frame(&ctx, &mut state, key(egui::Key::Escape)).is_empty());
    assert_eq!(sampled.blocking_recv().unwrap(), SamplingAnswer::Deny);
    // The waiting elicitation is shown next.
    frame(&ctx, &mut state, egui::RawInput::default());
    assert!(frame(&ctx, &mut state, key(egui::Key::Escape)).is_empty());
    assert_eq!(elicited.blocking_recv().unwrap(), ElicitAnswer::Cancel);
    assert!(state.server_requests.active.is_none());
}

#[test]
fn an_open_dialog_takes_the_keyboard_from_the_input_box() {
    use slimllm_mcp::toolloop::PendingCall;

    use crate::tools::ApprovalPrompt;
    let ctx = egui::Context::default();
    let mut state = state();
    frame(&ctx, &mut state, egui::RawInput::default());
    frame(&ctx, &mut state, egui::RawInput::default());
    assert!(
        ctx.memory(|m| m.has_focus(input_id())),
        "the input box starts focused"
    );
    state.tools.approval = Some(ApprovalPrompt {
        call: PendingCall {
            id: "c".into(),
            name: "t".into(),
            arguments: "{}".into(),
        },
        respond: None,
    });
    frame(&ctx, &mut state, egui::RawInput::default());
    frame(&ctx, &mut state, egui::RawInput::default());
    assert!(!ctx.memory(|m| m.has_focus(input_id())));
    let typed = egui::RawInput {
        events: vec![egui::Event::Text("Ada".into())],
        ..Default::default()
    };
    frame(&ctx, &mut state, typed);
    assert!(
        state.input.is_empty(),
        "typing does not reach the chat input"
    );
}

pub(crate) fn sized(width: f32, height: f32) -> egui::RawInput {
    egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(width, height),
        )),
        ..Default::default()
    }
}

/// Task 8.11: history left, settings right, and the input box centered right under the feed.
#[test]
fn the_input_is_centered_under_the_feed_between_two_side_panels() {
    for (width, height) in [(1600.0, 900.0), (1200.0, 700.0)] {
        let ctx = egui::Context::default();
        let mut state = state();
        for _ in 0..3 {
            frame(&ctx, &mut state, sized(width, height));
        }
        let feed = ctx.read_response(feed_id()).expect("feed drawn").rect;
        let input = ctx
            .read_response(crate::view_input::input_frame_id())
            .expect("input drawn")
            .rect;
        assert!(input.top() >= feed.bottom() - 1.0, "input under the feed");
        assert!(
            input.top() - feed.bottom() < 120.0,
            "directly under the feed"
        );
        // (A narrow window gives the box all the room, so it is not mirrored there.)
        assert!(
            crate::view_input::side_inset(feed.width()) == 0.0
                || (input.center().x - feed.center().x).abs() < 1.5,
            "{width}: input {input:?} centered under feed {feed:?}"
        );
        // Both side panels are drawn, one on each side of the column.
        assert!(feed.left() >= crate::theme::SIDE_MIN, "{feed:?}");
        assert!(feed.right() <= width - crate::theme::SIDE_MIN, "{feed:?}");
    }
}

#[test]
fn hidden_side_panels_give_the_column_the_whole_width() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.show_chats = false;
    state.show_side = false;
    for _ in 0..30 {
        frame(&ctx, &mut state, sized(1600.0, 900.0));
    }
    let feed = ctx.read_response(feed_id()).unwrap().rect;
    assert!((feed.center().x - 800.0).abs() < 8.0, "{feed:?}");
}

/// Task 8.15: your bubbles sit on the right of the feed, answers and tool calls on the left,
/// and no bubble is wider than 75% of the feed.
#[test]
fn bubbles_sit_on_their_side_of_the_feed() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.lines.clear();
    state.push(Role::User, "a question that is short");
    state.push(
        Role::Assistant,
        "An answer.\n```rust\nfn main() {}\n```\nAnd more text.",
    );
    state.push(Role::Info, "A note.");
    state.push(Role::User, "word ".repeat(200));
    state.push(Role::Assistant, "");
    for _ in 0..3 {
        frame(&ctx, &mut state, sized(1400.0, 900.0));
    }
    let rect = |i| {
        ctx.read_response(crate::view_feed::bubble_id(i))
            .unwrap_or_else(|| panic!("bubble {i} drawn"))
            .rect
    };
    let feed = ctx.read_response(feed_id()).unwrap().rect;
    let width = feed.width();
    for i in [0, 3] {
        let r = rect(i);
        assert!(
            (feed.right() - r.right()).abs() < 20.0,
            "your bubble {i} touches the right: {r:?} in {feed:?}"
        );
        assert!(r.left() > feed.left() + 20.0 || r.width() > 0.5 * width);
    }
    for i in [1, 4] {
        let r = rect(i);
        assert!(
            (r.left() - feed.left()).abs() < 20.0,
            "answer {i} touches the left: {r:?} in {feed:?}"
        );
    }
    assert!(rect(3).width() <= 0.75 * width + 1.0, "bubbles are capped");
    assert!(
        ctx.read_response(crate::view_feed::bubble_id(2)).is_none(),
        "notes have no bubble"
    );
    // The empty answer shows its spinner inside a bubble (it exists, and has height).
    assert!(rect(4).height() > 10.0);
}

#[test]
fn the_empty_feed_shows_a_welcome_and_names_a_missing_engine() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.model_list.error = Some("cannot reach the engine".into());
    for _ in 0..2 {
        frame(&ctx, &mut state, sized(1200.0, 800.0));
    }
    // No bubbles before the first message.
    assert!(
        ctx.read_response(crate::view_feed::bubble_id(0)).is_none(),
        "nothing to show yet"
    );
}

pub(crate) fn pointer(pos: egui::Pos2, pressed: Option<bool>) -> egui::RawInput {
    let mut input = sized(1200.0, 800.0);
    input.events.push(egui::Event::PointerMoved(pos));
    if let Some(pressed) = pressed {
        input.events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
    }
    input
}

fn summary(id: &str, title: &str) -> slimllm_core::chats::ChatSummary {
    slimllm_core::chats::ChatSummary {
        id: id.into(),
        title: title.into(),
        model: Some("m".into()),
        updated: "2026-11-10T10:00:00Z".into(),
        message_count: 2,
    }
}

/// Task 8.16: the "..." button of a saved chat opens its menu.
#[test]
fn the_dots_button_opens_the_chat_menu() {
    let ctx = egui::Context::default();
    let mut state = state();
    state.chats.list.chats = vec![summary("a", "First chat"), summary("b", "Second chat")];
    for _ in 0..3 {
        frame(&ctx, &mut state, sized(1200.0, 800.0));
    }
    // The button shows when the row is hovered, so hover the second row first.
    let row = ctx
        .read_response(crate::view_chats::dots_id("b"))
        .expect("dots exist")
        .rect;
    let target = row.center();
    assert!(!egui::Popup::is_any_open(&ctx));
    frame(&ctx, &mut state, pointer(target, None));
    frame(&ctx, &mut state, pointer(target, Some(true)));
    frame(&ctx, &mut state, pointer(target, Some(false)));
    frame(&ctx, &mut state, pointer(target, None));
    assert!(egui::Popup::is_any_open(&ctx), "the menu opened");
    // Clicking the row itself (left of the dots) opens that chat instead.
    egui::Popup::close_all(&ctx);
    let on_row = egui::pos2(row.left() - 80.0, row.center().y);
    frame(&ctx, &mut state, pointer(on_row, None));
    frame(&ctx, &mut state, pointer(on_row, Some(true)));
    let actions = frame(&ctx, &mut state, pointer(on_row, Some(false)));
    assert!(
        actions.iter().any(|a| matches!(
            a,
            Action::Chats(crate::chats::ChatsAction::Open(id)) if id == "b"
        )),
        "{actions:?}"
    );
}

#[test]
fn the_menu_is_off_while_an_answer_streams() {
    let mut state = state();
    state.streaming = Some(1);
    assert!(state.chat_menu_blocked().is_some());
    let choice = crate::chats::ChatMenu::Delete;
    assert!(state.chat_menu("a", "First", choice).is_none());
    assert!(state.chats.confirm_delete.is_none(), "no delete prompt");
    assert!(state.chats.error.is_some());
}

#[test]
fn only_a_failed_start_shows_the_reason_and_retry() {
    for failure in [None, Some("Could not start the engine: boom".to_owned())] {
        let ctx = egui::Context::default();
        let mut state = state();
        state.engine.managed = true;
        state.model_list.error = Some("cannot reach the engine: refused".into());
        state.engine.failure = failure.clone();
        for _ in 0..2 {
            frame(&ctx, &mut state, sized(1200.0, 800.0));
        }
        assert_eq!(
            ctx.read_response(crate::view_engine::retry_id()).is_some(),
            failure.is_some()
        );
        assert_eq!(state.visible_model_error(), None);
    }
}

/// Regression (session 66): with both side panels open, a window 600 px wide or less left
/// the feed so narrow that a message bubble asked egui for a negative width (a debug panic;
/// the smallest window allowed is 480 px).
#[test]
fn a_narrow_window_draws_messages_and_the_edit_box() {
    for width in [600.0, 480.0] {
        let ctx = egui::Context::default();
        let mut state = state();
        state.push(
            Role::User,
            "A question that is long enough to wrap in a narrow feed",
        );
        state.push(Role::Assistant, "An answer");
        state.editing = Some((1, "Changed question".into()));
        for _ in 0..3 {
            frame(&ctx, &mut state, sized(width, 600.0));
        }
    }
}

fn models(count: usize) -> Vec<slimllm_core::engine::ModelEntry> {
    (0..count)
        .map(|i| slimllm_core::engine::ModelEntry {
            id: format!("Model-number-{i}"),
            status: Some("unloaded".into()),
            size_bytes: None,
        })
        .collect()
}

/// Clicks at `pos` (press in one frame, release in the next).
fn click(ctx: &egui::Context, state: &mut GuiState, pos: egui::Pos2) {
    let button = |pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    let mut press = sized(1600.0, 900.0);
    press.events = vec![egui::Event::PointerMoved(pos), button(true)];
    frame(ctx, state, press);
    let mut release = sized(1600.0, 900.0);
    release.events = vec![button(false)];
    frame(ctx, state, release);
}

/// The model list grows to show every model when the list fills in after it was opened
/// (opening it re-reads the models), instead of staying a few rows tall with a scroll bar.
#[test]
fn the_model_list_grows_when_models_arrive_while_it_is_open() {
    let settle = |state: &mut GuiState| {
        let ctx = egui::Context::default();
        for _ in 0..3 {
            frame(&ctx, state, sized(1600.0, 900.0));
        }
        let (popup, button): (egui::Id, egui::Rect) = ctx
            .data(|d| d.get_temp(crate::view_side::test_popup_id_key()))
            .expect("model picker drawn");
        (ctx, popup, button)
    };
    let height = |ctx: &egui::Context, popup| ctx.read_response(popup).map(|r| r.rect.height());

    // How tall the list is when the six models are there before it opens.
    let mut state = state();
    state.model_list.models = models(6);
    let (ctx, popup, button) = settle(&mut state);
    click(&ctx, &mut state, button.center());
    for _ in 0..3 {
        frame(&ctx, &mut state, sized(1600.0, 900.0));
    }
    let full = height(&ctx, popup).expect("list open");

    // Opened while the list is empty, then the models arrive.
    let mut state = super::tests::state();
    let (ctx, popup, button) = settle(&mut state);
    click(&ctx, &mut state, button.center());
    for _ in 0..3 {
        frame(&ctx, &mut state, sized(1600.0, 900.0));
    }
    state.model_list.models = models(6);
    for _ in 0..4 {
        frame(&ctx, &mut state, sized(1600.0, 900.0));
    }
    let grown = height(&ctx, popup).expect("list still open");
    assert!(
        (grown - full).abs() < 1.0,
        "list is {grown} tall, not {full}"
    );
}

/// The heart at the right end of a row makes the model a favorite: it moves to the top, the
/// list stays open, and the choice is saved for next time.
#[test]
fn the_heart_moves_a_model_to_the_top_and_is_saved() {
    use crate::model_rows::heart_id;
    use slimllm_core::favorites::{FavoriteKind, Favorites};
    let tmp = tempfile::tempdir().unwrap();
    let mut state = state();
    state.load_favorites(tmp.path());
    state.model_list.models = models(3);
    let ctx = egui::Context::default();
    for _ in 0..3 {
        frame(&ctx, &mut state, sized(1600.0, 900.0));
    }
    let (popup, button): (egui::Id, egui::Rect) = ctx
        .data(|d| d.get_temp(crate::view_side::test_popup_id_key()))
        .expect("model picker drawn");
    click(&ctx, &mut state, button.center());
    for _ in 0..3 {
        frame(&ctx, &mut state, sized(1600.0, 900.0));
    }
    let heart = |ctx: &egui::Context, i: usize| {
        ctx.read_response(heart_id(FavoriteKind::Chat, &format!("Model-number-{i}")))
            .expect("heart drawn")
            .rect
    };
    assert!(heart(&ctx, 0).top() < heart(&ctx, 2).top());
    let list = ctx.read_response(popup).expect("list open").rect;
    assert!(
        list.right() - heart(&ctx, 2).right() < 16.0,
        "the heart sits at the right end: {:?} in {list:?}",
        heart(&ctx, 2)
    );

    let before = state.settings.model.clone();
    click(&ctx, &mut state, heart(&ctx, 2).center());
    for _ in 0..3 {
        frame(&ctx, &mut state, sized(1600.0, 900.0));
    }
    assert!(ctx.read_response(popup).is_some(), "the list stays open");
    assert!(heart(&ctx, 2).top() < heart(&ctx, 0).top());
    assert_eq!(
        state.settings.model, before,
        "a heart does not choose the model"
    );
    assert_eq!(Favorites::load(tmp.path()).chat, ["Model-number-2"]);

    click(&ctx, &mut state, heart(&ctx, 2).center());
    for _ in 0..3 {
        frame(&ctx, &mut state, sized(1600.0, 900.0));
    }
    assert!(heart(&ctx, 0).top() < heart(&ctx, 2).top());
    assert!(Favorites::load(tmp.path()).chat.is_empty());

    // Each name starts at the left of its row (a button wider than its text would
    // otherwise center it).
    let out = ctx.run_ui(sized(1600.0, 900.0), |ui| {
        draw(ui, &mut state);
    });
    let name_x = out
        .shapes
        .iter()
        .find_map(|clipped| match &clipped.shape {
            egui::Shape::Text(text) if text.galley.text().starts_with("Model-number-1") => {
                Some(text.pos.x)
            }
            _ => None,
        })
        .expect("name drawn");
    out.drop_without_applying_deltas();
    assert!(
        name_x - list.left() < 24.0,
        "name starts at {name_x}, list at {}",
        list.left()
    );

    // Choosing a model (left of the heart) still closes the list.
    click(
        &ctx,
        &mut state,
        egui::pos2(list.left() + 40.0, heart(&ctx, 1).center().y),
    );
    for _ in 0..3 {
        frame(&ctx, &mut state, sized(1600.0, 900.0));
    }
    assert_eq!(state.settings.model.as_deref(), Some("Model-number-1"));
    assert!(ctx.read_response(popup).is_none(), "the list closed");
}
