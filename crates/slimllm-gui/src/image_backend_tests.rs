use std::time::Duration;

use slimllm_core::paths::AppPaths;
use slimllm_image::fakes::{FakeEngine, fake_images};
use slimllm_image::ops_types::State;
use slimllm_image::store_types::TurnStatus;
use tokio::runtime::Handle;

use super::*;
use crate::backend::Backend;
use crate::backend::tests::{setup, until};

struct Rig {
    _dir: tempfile::TempDir,
    state: GuiState,
    window: Backend,
    image: ImageBackend,
}

async fn rig(engine: FakeEngine) -> Rig {
    let dir = tempfile::tempdir().expect("temp dir");
    let paths = AppPaths::from_roots(dir.path().join("config"), dir.path().join("data"), None);
    std::fs::create_dir_all(dir.path().join("data")).expect("data dir");
    let images_dir = paths.data_dir().join("images");
    let images = fake_images(&Handle::current(), paths, engine);
    let (mut state, window, _) = setup(None).await;
    let image = ImageBackend::from_images(Handle::current(), window.tx.clone(), images, images_dir);
    image.initialize(&mut state);
    Rig {
        _dir: dir,
        state,
        window,
        image,
    }
}

fn first_turn_is(state: &GuiState, status: TurnStatus) -> bool {
    state.image.status.state == State::Idle
        && state
            .image
            .current
            .as_ref()
            .is_some_and(|c| c.turns.last().is_some_and(|t| t.status == status))
}

async fn send(rig: &mut Rig, prompt: &str) {
    rig.state.image.input = prompt.into();
    rig.image.perform(&mut rig.state, ImageAction::Send);
}

#[tokio::test(flavor = "multi_thread")]
async fn load_and_unload_reach_the_window() {
    let mut rig = rig(FakeEngine::new()).await;
    rig.image.perform(&mut rig.state, ImageAction::Load);
    until(&mut rig.state, &mut rig.window, |s| {
        s.image.status.loaded && s.image.status.state == State::Idle
    })
    .await;
    rig.image.perform(&mut rig.state, ImageAction::Unload);
    until(&mut rig.state, &mut rig.window, |s| {
        !s.image.status.loaded && !s.image.status.holds_gpu
    })
    .await;
    assert!(rig.state.image.error.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn send_ends_with_a_done_turn_in_the_list_and_idle_status() {
    let mut rig = rig(FakeEngine::new()).await;
    assert!(rig.state.image.enabled);
    send(&mut rig, "a red cube").await;
    assert!(rig.state.image.input.is_empty());
    until(&mut rig.state, &mut rig.window, |s| {
        first_turn_is(s, TurnStatus::Done) && !s.image.conversations.is_empty()
    })
    .await;
    assert_eq!(rig.state.image.conversations[0].pictures, 1);
    assert_eq!(rig.state.image.status.state, State::Idle);
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_gives_a_stopped_turn() {
    let slow = FakeEngine::new().step_delay(Duration::from_millis(100));
    let mut rig = rig(slow).await;
    send(&mut rig, "a slow fox").await;
    until(&mut rig.state, &mut rig.window, |s| {
        s.image.status.state == State::Working
    })
    .await;
    rig.image.perform(&mut rig.state, ImageAction::Stop);
    until(&mut rig.state, &mut rig.window, |s| {
        first_turn_is(s, TurnStatus::Stopped)
    })
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn fork_opens_a_new_chat_with_the_picture_attached() {
    let mut rig = rig(FakeEngine::new()).await;
    send(&mut rig, "a red fox").await;
    until(&mut rig.state, &mut rig.window, |s| {
        first_turn_is(s, TurnStatus::Done)
    })
    .await;
    let turn = rig.state.image.current.as_ref().unwrap().turns[0]
        .id
        .clone();
    rig.image
        .perform(&mut rig.state, ImageAction::Fork { turn });
    assert!(rig.state.image.current.is_none());
    assert!(rig.state.image.input.is_empty());
    let [picture] = rig.state.image.attached.as_slice() else {
        panic!("one picture attached");
    };
    assert!(picture.is_file());
}

/// Looking at another chat while a picture is made: it carries on, finishes, and the view
/// stays where the person put it.
#[tokio::test(flavor = "multi_thread")]
async fn a_picture_carries_on_while_another_chat_is_open() {
    let slow = FakeEngine::new().step_delay(Duration::from_millis(100));
    let mut rig = rig(slow).await;
    send(&mut rig, "an old cube").await;
    until(&mut rig.state, &mut rig.window, |s| {
        first_turn_is(s, TurnStatus::Done)
    })
    .await;
    let old = rig.state.image.current.clone().expect("old chat").id;

    rig.image.perform(&mut rig.state, ImageAction::New);
    send(&mut rig, "a slow fox").await;
    until(&mut rig.state, &mut rig.window, |s| {
        s.image.status.state == State::Working && s.image.current.is_some()
    })
    .await;
    let making = rig.state.image.current.clone().expect("new chat").id;

    let open = ImageAction::Open { id: old.clone() };
    rig.image.perform(&mut rig.state, open);
    until(&mut rig.state, &mut rig.window, |s| {
        s.image.status.state == State::Idle
            && s.image
                .conversations
                .iter()
                .filter(|c| c.pictures == 1)
                .count()
                == 2
    })
    .await;
    let shown = rig.state.image.current.as_ref().expect("shown");
    assert_eq!(shown.id, old);
    let made = rig.image.images.open(&making).expect("new chat");
    assert_eq!(made.turns[0].status, TurnStatus::Done);
    assert!(rig.state.image.error.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn retry_replaces_the_turn_and_open_loads_it() {
    let mut rig = rig(FakeEngine::new()).await;
    send(&mut rig, "a red cube").await;
    until(&mut rig.state, &mut rig.window, |s| {
        first_turn_is(s, TurnStatus::Done)
    })
    .await;
    let conversation = rig.state.image.current.clone().expect("conversation");
    let turn = conversation.turns[0].id.clone();
    let retry = ImageAction::Retry { turn: turn.clone() };
    rig.image.perform(&mut rig.state, retry);
    until(&mut rig.state, &mut rig.window, |s| {
        s.image.status.state == State::Idle
            && s.image.current.as_ref().is_some_and(|c| {
                matches!(c.turns.as_slice(), [t] if t.id != turn && t.status == TurnStatus::Done)
            })
    })
    .await;
    rig.image.perform(&mut rig.state, ImageAction::New);
    assert!(rig.state.image.current.is_none());
    rig.image.perform(
        &mut rig.state,
        ImageAction::Open {
            id: conversation.id.clone(),
        },
    );
    let opened = rig.state.image.current.as_ref().expect("opened");
    assert_eq!(opened.turns.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn export_writes_the_png_and_refuses_to_replace_without_permission() {
    let mut rig = rig(FakeEngine::new()).await;
    send(&mut rig, "a red cube").await;
    until(&mut rig.state, &mut rig.window, |s| {
        first_turn_is(s, TurnStatus::Done)
    })
    .await;
    let conversation = rig.state.image.current.clone().expect("conversation");
    let turn = conversation.turns[0].id.clone();
    let out = tempfile::tempdir().expect("out dir");
    let target = out.path().join("cube.png");
    let images = &rig.image.images;
    ops::export_to(images, &conversation.id, &turn, &target, false).expect("first export");
    assert!(std::fs::read(&target).expect("png").starts_with(b"\x89PNG"));
    let second = ops::export_to(images, &conversation.id, &turn, &target, false);
    assert_eq!(second.expect_err("exists"), "That file already exists.");
    ops::export_to(images, &conversation.id, &turn, &target, true).expect("replace");
}

/// A picker that answers `picked` and a file manager that only remembers what it was asked.
type Shown = Arc<Mutex<Vec<PathBuf>>>;

fn fake_desktop(rig: &mut Rig, picked: Option<PathBuf>) -> Shown {
    let shown = Shown::default();
    let log = Arc::clone(&shown);
    rig.image.desktop = ops::Desktop {
        pick: Arc::new(move |_| picked.clone()),
        show: Arc::new(move |folder| {
            log.lock().expect("log").push(folder.to_path_buf());
            Ok(())
        }),
    };
    shown
}

async fn opened(shown: &Shown, times: usize) {
    for _ in 0..500 {
        if shown.lock().expect("log").len() >= times {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the folder was not opened");
}

#[tokio::test(flavor = "multi_thread")]
async fn picking_the_output_folder_copies_the_pictures_and_opens_it() {
    let mut rig = rig(FakeEngine::new()).await;
    send(&mut rig, "a red cube").await;
    until(&mut rig.state, &mut rig.window, |s| {
        first_turn_is(s, TurnStatus::Done)
    })
    .await;
    let out = tempfile::tempdir().expect("temp dir");
    let folder = out.path().join("pictures");
    let shown = fake_desktop(&mut rig, Some(folder.clone()));
    rig.image.perform(&mut rig.state, ImageAction::PickOutput);
    until(&mut rig.state, &mut rig.window, |s| {
        s.image.notice.is_some()
    })
    .await;
    opened(&shown, 1).await;
    let note = format!("Copied 1 picture to {}.", folder.display());
    assert_eq!(rig.state.image.notice.as_deref(), Some(note.as_str()));
    assert_eq!(rig.state.image.output.as_deref(), Some(folder.as_path()));
    assert_eq!(std::fs::read_dir(&folder).expect("copies").count(), 1);

    // The next Folder click only opens it.
    rig.image.perform(&mut rig.state, ImageAction::OpenFolder);
    opened(&shown, 2).await;
    assert_eq!(shown.lock().expect("log")[1], folder);
    assert!(rig.state.image.error.is_none());

    // "Copy missing pictures now" answers even when nothing was due.
    rig.state.image.notice = None;
    rig.image.perform(&mut rig.state, ImageAction::CopyMissing);
    until(&mut rig.state, &mut rig.window, |s| {
        s.image.notice.is_some()
    })
    .await;
    let note = format!("Copied 0 pictures to {}.", folder.display());
    assert_eq!(rig.state.image.notice.as_deref(), Some(note.as_str()));
}

#[tokio::test(flavor = "multi_thread")]
async fn cancelling_the_picker_changes_nothing_and_a_bad_folder_is_said() {
    let mut rig = rig(FakeEngine::new()).await;
    let shown = fake_desktop(&mut rig, None);
    rig.image.perform(&mut rig.state, ImageAction::PickOutput);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(rig.image.images.store().output().folder.is_none());
    assert!(shown.lock().expect("log").is_empty());

    rig.image.perform(&mut rig.state, ImageAction::CopyMissing);
    until(&mut rig.state, &mut rig.window, |s| s.image.error.is_some()).await;
    assert_eq!(
        rig.state.image.error.as_deref(),
        Some("Pick an Output folder first.")
    );

    fake_desktop(&mut rig, Some("not-a-full-path".into()));
    rig.image.perform(&mut rig.state, ImageAction::PickOutput);
    until(&mut rig.state, &mut rig.window, |s| s.image.error.is_some()).await;
    assert!(rig.image.images.store().output().folder.is_none());
}

#[path = "image_backend_delete_tests.rs"]
mod delete;
