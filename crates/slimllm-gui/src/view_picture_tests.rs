use eframe::egui;
use slimllm_core::paths::AppPaths;
use slimllm_image::fakes::{FakeEngine, fake_images};
use slimllm_image::store_types::TurnStatus;
use tokio::runtime::Handle;

use super::*;
use crate::backend::Backend;
use crate::backend::tests::{ask, setup, until};
use crate::image_backend::ImageBackend;
use crate::state::{Role, Tool};
use crate::view::tests::{frame, pointer, sized};

const PROPOSE: &str = "CALL picture__draw {\"prompt\":\"a fox in the snow\"}";

struct Rig {
    _dir: tempfile::TempDir,
    state: GuiState,
    backend: Backend,
}

/// The mock chat engine and a fake picture engine behind one window.
async fn rig() -> Rig {
    let dir = tempfile::tempdir().expect("temp dir");
    let paths = AppPaths::from_roots(dir.path().join("config"), dir.path().join("data"), None);
    std::fs::create_dir_all(dir.path().join("data")).expect("data dir");
    let images_dir = paths.data_dir().join("images");
    let images = fake_images(&Handle::current(), paths, FakeEngine::new());
    let (mut state, mut backend, _) = setup(Some("mock-model")).await;
    let image =
        ImageBackend::from_images(Handle::current(), backend.tx.clone(), images, images_dir);
    backend.set_image_backend(image, &mut state);
    Rig {
        _dir: dir,
        state,
        backend,
    }
}

async fn say(rig: &mut Rig, text: &str) {
    // After a picture the card is only given back when asked for.
    if rig.state.image.status.holds_gpu {
        let unload = Action::Image(crate::image_state::ImageAction::Unload);
        rig.backend.perform(&mut rig.state, unload);
        until(&mut rig.state, &mut rig.backend, |s| {
            !s.image.status.holds_gpu && !s.image.status.loaded
        })
        .await;
    }
    ask(&mut rig.state, &mut rig.backend, text);
    until(&mut rig.state, &mut rig.backend, |s| s.streaming.is_none()).await;
}

/// The line of each proposal card.
fn cards(state: &GuiState) -> Vec<usize> {
    (0..state.lines.len())
        .filter(|&i| {
            let block = state.lines[i].tool.as_ref();
            block.and_then(crate::state::proposed_prompt).is_some()
        })
        .collect()
}

/// Draws the window afresh; returns the context and where `id` is, if drawn.
fn find(state: &mut GuiState, id: egui::Id) -> (egui::Context, Option<egui::Pos2>) {
    let ctx = egui::Context::default();
    for _ in 0..3 {
        frame(&ctx, state, sized(1200.0, 800.0));
    }
    let at = ctx.read_response(id).map(|r| r.rect.center());
    (ctx, at)
}

/// Clicks the widget `id` and performs what the view asked for.
fn press(rig: &mut Rig, id: egui::Id) -> egui::Context {
    let (ctx, at) = find(&mut rig.state, id);
    let at = at.expect("the button is drawn");
    frame(&ctx, &mut rig.state, pointer(at, None));
    frame(&ctx, &mut rig.state, pointer(at, Some(true)));
    let actions = frame(&ctx, &mut rig.state, pointer(at, Some(false)));
    for action in actions {
        rig.backend.perform(&mut rig.state, action);
    }
    ctx
}

async fn drawn(rig: &mut Rig) {
    until(&mut rig.state, &mut rig.backend, |s| {
        s.image.current.as_ref().is_some_and(|c| {
            c.turns.len() == 1
                && c.turns[0].status == TurnStatus::Done
                && c.turns[0].prompt == "a fox in the snow"
        })
    })
    .await;
}

fn last_two(state: &GuiState) -> Vec<(Role, &str)> {
    let from = state.lines.len() - 2;
    state.lines[from..]
        .iter()
        .map(|l| (l.role, l.text.as_str()))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_proposal_shows_the_card_and_yes_draws_it_in_a_new_picture_chat() {
    let mut rig = rig().await;
    rig.state.image.input = "an older picture".into();
    let send = Action::Image(crate::image_state::ImageAction::Send);
    rig.backend.perform(&mut rig.state, send);
    until(&mut rig.state, &mut rig.backend, |s| {
        s.image.current.is_some() && s.image.status.state == slimllm_image::ops_types::State::Idle
    })
    .await;
    let older = rig.state.image.current.as_ref().map(|c| c.id.clone());

    say(&mut rig, PROPOSE).await;
    let [card] = cards(&rig.state)[..] else {
        panic!("one card: {:?}", rig.state.lines);
    };
    let (ctx, yes) = find(&mut rig.state, yes_id(card));
    assert!(yes.is_some());
    assert!(ctx.read_response(change_id(card)).is_some());
    assert!(
        ctx.read_response(crate::view_feed::resume_button_id())
            .is_none()
    );

    press(&mut rig, yes_id(card));
    assert_eq!(rig.state.tool, Tool::Images);
    assert_eq!(
        rig.state.lines.last().map(|l| l.text.as_str()),
        Some("Okay")
    );
    drawn(&mut rig).await;
    assert_ne!(
        rig.state.image.current.as_ref().map(|c| c.id.clone()),
        older
    );

    // Answered: the card stays, its buttons go.
    rig.state.select_tool(Tool::Chat);
    assert_eq!(cards(&rig.state), [card]);
    assert!(find(&mut rig.state, yes_id(card)).1.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_typed_yes_draws_without_asking_the_model() {
    let mut rig = rig().await;
    say(&mut rig, PROPOSE).await;
    rig.state.input = " Yes. ".into();
    let action = rig.state.submit().expect("yes acts");
    assert!(matches!(&action, Action::DrawPicture(p) if p == "a fox in the snow"));
    rig.backend.perform(&mut rig.state, action);
    assert_eq!(rig.state.streaming, None);
    assert_eq!(rig.state.tool, Tool::Images);
    assert_eq!(
        last_two(&rig.state),
        [(Role::User, "Yes."), (Role::Assistant, "Okay")]
    );
    let saved = rig.state.current_messages();
    assert_eq!(saved.last().map(|m| m.content.as_str()), Some("Okay"));
    drawn(&mut rig).await;
    // The status arrives apart from the finished picture.
    until(&mut rig.state, &mut rig.backend, |s| {
        s.image.status.state == slimllm_image::ops_types::State::Idle && s.image.status.loaded
    })
    .await;

    // Nothing is open any more, so another yes is an ordinary message.
    rig.state.input = "yes".into();
    // The picture model still holds the graphics card, so Chat waits for Release.
    assert!(rig.state.submit().is_none());
    assert_eq!(rig.state.input, "yes");
}

#[tokio::test(flavor = "multi_thread")]
async fn anything_else_goes_to_the_model_and_only_the_newest_card_has_buttons() {
    let mut rig = rig().await;
    say(&mut rig, PROPOSE).await;
    say(&mut rig, "make it blue").await;
    assert_eq!(rig.state.tool, Tool::Chat);
    let answer = rig.state.lines.last().expect("an answer");
    assert_eq!(answer.role, Role::Assistant);
    assert!(!answer.text.is_empty());
    let first = cards(&rig.state)[0];
    assert!(find(&mut rig.state, yes_id(first)).1.is_none());

    say(&mut rig, PROPOSE).await;
    let both = cards(&rig.state);
    assert_eq!(both.len(), 2);
    assert!(find(&mut rig.state, yes_id(both[0])).1.is_none());
    assert!(find(&mut rig.state, yes_id(both[1])).1.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn change_puts_the_cursor_in_the_chat_box() {
    let mut rig = rig().await;
    say(&mut rig, PROPOSE).await;
    let card = cards(&rig.state)[0];
    let ctx = press(&mut rig, change_id(card));
    frame(&ctx, &mut rig.state, sized(1200.0, 800.0));
    assert!(ctx.memory(|m| m.has_focus(crate::view_input::input_id())));
    assert!(rig.state.changing_picture());
    assert_eq!(rig.state.tool, Tool::Chat);
    say(&mut rig, "make it blue").await;
    assert!(!rig.state.changing_picture());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reopened_chat_shows_the_card() {
    let mut rig = rig().await;
    say(&mut rig, PROPOSE).await;
    let chat = rig.state.take_save().expect("a chat to save");
    rig.state.start_new_chat();
    assert!(cards(&rig.state).is_empty());
    rig.state.open_chat(chat);
    let card = cards(&rig.state)[0];
    assert!(find(&mut rig.state, yes_id(card)).1.is_some());
}

async fn draw_this(rig: &mut Rig) {
    press(rig, crate::view_input::draw_this_id());
    until(&mut rig.state, &mut rig.backend, |s| s.streaming.is_none()).await;
}

/// The words on the newest card.
fn card_prompt(state: &GuiState) -> String {
    let card = *cards(state).last().expect("a card");
    let block = state.lines[card].tool.as_ref().expect("a tool block");
    crate::state::proposed_prompt(block).expect("a proposal")
}

#[tokio::test(flavor = "multi_thread")]
async fn draw_this_is_hidden_without_images() {
    let (mut plain, _, _) = setup(Some("mock-model")).await;
    plain.input = "a fox".into();
    let id = crate::view_input::draw_this_id();
    assert!(find(&mut plain, id).1.is_none());
    let mut rig = rig().await;
    assert!(find(&mut rig.state, id).1.is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn draw_this_turns_the_box_or_the_last_message_into_a_card() {
    let mut rig = rig().await;
    assert!(rig.state.draw_this_blocked().is_some());
    rig.state.input = "a fox".into();
    draw_this(&mut rig).await;
    assert!(rig.state.input.is_empty());
    assert_eq!(card_prompt(&rig.state), "Hello from mock engine.");
    let card = cards(&rig.state)[0];
    assert_eq!(rig.state.lines[card - 2].role, Role::User);
    assert_eq!(rig.state.lines[card - 2].text, "a fox");
    assert!(find(&mut rig.state, yes_id(card)).1.is_some());

    // An empty box takes the last message; the card is saved and survives reopening.
    draw_this(&mut rig).await;
    assert_eq!(cards(&rig.state).len(), 2);
    let chat = rig.state.take_save().expect("a chat to save");
    rig.state.start_new_chat();
    rig.state.open_chat(chat);
    assert_eq!(cards(&rig.state).len(), 2);
    assert_eq!(card_prompt(&rig.state), "Hello from mock engine.");
}

#[tokio::test(flavor = "multi_thread")]
async fn draw_this_keeps_the_persons_words_when_the_engine_is_down() {
    let mut rig = rig().await;
    rig.state.settings.base_url = "http://127.0.0.1:1".into();
    rig.backend.client = std::sync::Arc::new(
        slimllm_core::chat::ChatClient::new(&rig.state.settings).expect("client"),
    );
    rig.state.input = "a fox in the snow".into();
    draw_this(&mut rig).await;
    assert_eq!(card_prompt(&rig.state), "a fox in the snow");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_tool_is_offered_only_when_pictures_are_set_up() {
    let offered = |state: &mut GuiState| {
        state.input = "draw a fox".into();
        match state.submit() {
            Some(Action::Send(out)) => out.picture,
            other => panic!("expected a send: {other:?}"),
        }
    };
    let (mut plain, _, _) = setup(Some("mock-model")).await;
    assert!(!offered(&mut plain));
    let mut rig = rig().await;
    assert!(offered(&mut rig.state));
    rig.state.streaming = None;
    rig.state.image.ready.model = false;
    assert!(!offered(&mut rig.state));
}

#[tokio::test(flavor = "multi_thread")]
async fn cancel_takes_the_proposal_back_by_button_and_by_word() {
    let mut rig = rig().await;
    say(&mut rig, PROPOSE).await;
    let card = cards(&rig.state)[0];
    press(&mut rig, cancel_id(card));
    assert_eq!(rig.state.tool, Tool::Chat);
    assert_eq!(rig.state.streaming, None);
    assert!(rig.state.open_picture().is_none());
    assert!(find(&mut rig.state, yes_id(card)).1.is_none());
    assert!(find(&mut rig.state, cancel_id(card)).1.is_none());

    say(&mut rig, PROPOSE).await;
    rig.state.input = "Don't draw that.".into();
    assert!(rig.state.submit().is_none());
    assert!(rig.state.input.is_empty() && rig.state.open_picture().is_none());
    assert_eq!(last_two(&rig.state)[0], (Role::User, "Don't draw that."));
    // Without a proposal the same words are an ordinary message.
    rig.state.input = "no".into();
    assert!(matches!(rig.state.submit(), Some(Action::Send(_))));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_icon_under_an_answer_draws_that_answer() {
    let mut rig = rig().await;
    rig.state.push(Role::User, "Tell me about foxes.");
    rig.state
        .push(Role::Assistant, "A red fox sleeps in the snow.");
    rig.state.push(Role::User, "Thanks.");
    rig.state.push(Role::Assistant, "You are welcome.");
    let fox = rig.state.lines.len() - 3;
    let id = crate::view_feed::draw_answer_id(fox);
    let (ctx, at) = find(&mut rig.state, id);
    let at = at.expect("the icon is drawn");
    frame(&ctx, &mut rig.state, pointer(at, None));
    frame(&ctx, &mut rig.state, pointer(at, Some(true)));
    let mut actions = frame(&ctx, &mut rig.state, pointer(at, Some(false)));
    let Some(Action::DrawThis(ask)) = actions.pop() else {
        panic!("expected Draw this");
    };
    assert_eq!(ask.request, "A red fox sleeps in the snow.");
    assert!(ask.conversation.starts_with("Person: Tell me about foxes."));
    assert!(
        ask.conversation
            .ends_with("Assistant: A red fox sleeps in the snow.")
    );
    rig.backend.perform(&mut rig.state, Action::DrawThis(ask));
    until(&mut rig.state, &mut rig.backend, |s| s.streaming.is_none()).await;
    assert_eq!(cards(&rig.state).len(), 1);

    let (mut plain, _, _) = setup(Some("mock-model")).await;
    plain.push(Role::User, "Hello");
    plain.push(Role::Assistant, "Hi");
    let last = plain.lines.len() - 1;
    let id = crate::view_feed::draw_answer_id(last);
    assert!(find(&mut plain, id).1.is_none(), "Images is not set up");
}

#[tokio::test(flavor = "multi_thread")]
async fn an_empty_box_draws_the_last_thing_said_by_either_side() {
    let mut rig = rig().await;
    rig.state.push(Role::User, "Someone or something");
    rig.state
        .push(Role::Assistant, "A lighthouse in a storm, then.");
    let Some(Action::DrawThis(ask)) = rig.state.start_draw_this() else {
        panic!("expected Draw this");
    };
    assert_eq!(ask.request, "A lighthouse in a storm, then.");
}

#[tokio::test(flavor = "multi_thread")]
async fn yes_to_an_offer_shows_the_prompt_for_approval_and_yes_again_draws() {
    let mut rig = rig().await;
    rig.state.push(Role::User, "I like foxes.");
    let offer =
        "How about this prompt:\n\n\"A red fox asleep in deep snow\"\n\nWant me to draw it?";
    rig.state.push(Role::Assistant, offer);
    ask(&mut rig.state, &mut rig.backend, "Yes, please.");
    until(&mut rig.state, &mut rig.backend, |s| s.streaming.is_none()).await;
    assert_eq!(card_prompt(&rig.state), "A red fox asleep in deep snow");
    assert_eq!(rig.state.tool, Tool::Chat, "nothing is drawn unasked");
    rig.state.input = "yes".into();
    assert!(matches!(rig.state.submit(), Some(Action::DrawPicture(p))
        if p == "A red fox asleep in deep snow"));
}
