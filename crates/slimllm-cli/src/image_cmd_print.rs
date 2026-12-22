//! Plain-text output for `slimllm image list|show|status`.

use slimllm_image::ops_types::State;
use slimllm_image::store::Store;
use slimllm_image::store_types::{Conversation, TurnStatus};
use slimllm_image::{Images, Ready};

fn turn_word(status: TurnStatus) -> &'static str {
    match status {
        TurnStatus::Running => "running",
        TurnStatus::Done => "done",
        TurnStatus::Stopped => "stopped",
        TurnStatus::Failed => "failed",
    }
}

/// One line per conversation, newest first: ID, title, pictures, last change.
pub(crate) fn list_text(store: &Store) -> String {
    let list = store.list();
    if list.is_empty() {
        return "No saved picture conversations.\n".to_string();
    }
    let mut out = format!(
        "{:<24}  {:<30}  {:>8}  {}\n",
        "ID", "TITLE", "PICTURES", "UPDATED"
    );
    for s in list {
        out.push_str(&format!(
            "{:<24}  {:<30}  {:>8}  {}\n",
            s.id, s.title, s.pictures, s.updated
        ));
    }
    out
}

pub(crate) fn show_text(store: &Store, conversation: &Conversation) -> String {
    let mut out = format!(
        "{}  {}\nCreated {}, changed {}\n",
        conversation.id, conversation.title, conversation.created, conversation.updated
    );
    if conversation.turns.is_empty() {
        out.push_str("No turns yet.\n");
    }
    for turn in &conversation.turns {
        let file = turn
            .result
            .as_ref()
            .filter(|_| turn.status == TurnStatus::Done)
            .and_then(|r| store.picture_path(&conversation.id, &r.file).ok());
        let shown = file.map_or_else(|| "-".to_string(), |p| p.display().to_string());
        out.push_str(&format!(
            "{}  {:<8}  {}  {}\n",
            turn.id,
            turn_word(turn.status),
            turn.prompt,
            shown
        ));
        if let Some(error) = &turn.error {
            out.push_str(&format!("    error: {error}\n"));
        }
    }
    out
}

pub(crate) fn status_text(images: &Images) -> String {
    let status = images.status();
    let ready: Ready = images.ready();
    let state = match status.state {
        State::Idle => "idle",
        State::Working => "working",
        State::Loading => "loading",
        State::Releasing => "releasing",
    };
    let yes_no = |b: bool| if b { "yes" } else { "no" };
    let mut out = format!("State: {state}\n");
    if let Some(p) = status.progress {
        out.push_str(&format!("Progress: {} %\n", p.percent));
    }
    if let Some(current) = &status.current {
        out.push_str(&format!(
            "Making: conversation {} turn {}\n",
            current.conversation, current.turn
        ));
    }
    out.push_str(&format!("Model installed: {}\n", yes_no(ready.model)));
    out.push_str(&format!("Engine installed: {}\n", yes_no(ready.engine)));
    out.push_str(&format!(
        "CUDA libraries installed: {}\n",
        yes_no(ready.cuda)
    ));
    out.push_str(&format!(
        "Holds the graphics card: {}\n",
        yes_no(status.holds_gpu)
    ));
    out
}
