//! The worker's Upscale job: the turn it stores and the run itself. It neither takes the
//! graphics card nor gives it back.

use std::path::PathBuf;
use std::sync::Arc;

use crate::api::{Cancel, Picture, Progress, Request, Size};
use crate::error::{ImageError, Result};
use crate::ops_types::{Started, State};
use crate::store::Store;
use crate::store_types::{
    Conversation, Input, Turn, TurnKind, TurnResult, TurnStatus, next_turn_id,
};
use crate::upscale::{OnProgress, target_size};
use crate::worker::Worker;
use crate::worker_io::blocking;
use crate::worker_job::Prepared;

fn bad(text: &str) -> ImageError {
    ImageError::BadRequest(text.to_string())
}

/// The new turn for `turn` upscaled `factor` times.
pub(crate) fn upscale_job(
    conversation: &Conversation,
    turn: &str,
    factor: u32,
) -> Result<Prepared> {
    let source = conversation
        .turns
        .iter()
        .find(|t| t.id == turn && t.status == TurnStatus::Done);
    let Some((source, result)) = source.and_then(|t| t.result.as_ref().map(|r| (t, r))) else {
        return Err(bad(
            "That picture is not finished, so it cannot be upscaled.",
        ));
    };
    if source.kind == TurnKind::Upscale {
        return Err(bad(
            "That picture is already upscaled. Upscale the original.",
        ));
    }
    let from = Size {
        width: result.width,
        height: result.height,
    };
    let size = target_size(from, factor)?;
    Ok(Prepared {
        request: Request {
            prompt: source.prompt.clone(),
            refs: Vec::new(),
            size,
            seed: 0,
        },
        turn: Turn {
            id: next_turn_id(conversation),
            kind: TurnKind::Upscale,
            prompt: source.prompt.clone(),
            created: slimllm_core::chats::now(),
            inputs: vec![Input::Turn {
                turn: source.id.clone(),
            }],
            size,
            status: TurnStatus::Running,
            error: None,
            result: None,
            made_with: None,
            memory: Vec::new(),
            sent: None,
            copy: None,
        },
        attachments: Vec::new(),
        replaces: None,
    })
}

/// For an upscale turn, the file it starts from; None for every other kind.
pub(crate) fn source_picture(
    store: &Store,
    conversation: &Option<Conversation>,
    prepared: &Prepared,
) -> Result<Option<PathBuf>> {
    if prepared.turn.kind != TurnKind::Upscale {
        return Ok(None);
    }
    let missing = || bad("That picture is not available to upscale.");
    let conversation = conversation.as_ref().ok_or_else(missing)?;
    let file = prepared
        .turn
        .inputs
        .iter()
        .find_map(|input| match input {
            Input::Turn { turn } => conversation.turns.iter().find(|t| &t.id == turn),
            Input::Attached { .. } => None,
        })
        .and_then(|t| t.result.as_ref())
        .map(|r| r.file.as_str())
        .ok_or_else(missing)?;
    store.picture_path(&conversation.id, file).map(Some)
}

/// The picture (when there is one), then the turn's end.
fn save(
    store: &Store,
    target: &Started,
    status: TurnStatus,
    error: Option<String>,
    picture: Option<Picture>,
) -> Result<()> {
    let result = match picture {
        Some(picture) => {
            let (file, sha256) =
                store.save_picture(&target.conversation, &target.turn, &picture.png)?;
            Some(TurnResult {
                file,
                width: picture.size.width,
                height: picture.size.height,
                sha256,
            })
        }
        None => None,
    };
    store.update(&target.conversation, |c| {
        c.finish_turn(&target.turn, status, error.clone(), result.clone(), None)
    })
}

impl Worker {
    pub(crate) async fn enlarge(
        &mut self,
        started: Started,
        source: PathBuf,
        target: Size,
        cancel: Cancel,
    ) {
        let status = Arc::clone(&self.status_tx);
        let progress: OnProgress = Arc::new(move |p: Progress| {
            status.send_modify(|s| {
                if s.state == State::Working {
                    s.progress = Some(p);
                }
            });
        });
        let outcome = self
            .deps
            .upscaler
            .upscale(source, target, cancel.clone(), progress)
            .await;
        let (status, error, picture) = match outcome {
            Ok(picture) => (TurnStatus::Done, None, Some(picture)),
            Err(_) if cancel.is_cancelled() => (TurnStatus::Stopped, None, None),
            Err(error) => (TurnStatus::Failed, Some(error.to_string()), None),
        };
        let (store, target) = (self.store.clone(), started.clone());
        let saved = blocking(move || save(&store, &target, status, error, picture)).await;
        self.ended(started, status, saved).await;
    }
}

#[cfg(test)]
#[path = "worker_upscale_tests.rs"]
mod tests;
