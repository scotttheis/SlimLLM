//! Improve: a finished picture made again with the slower, better model, as a new turn below
//! the original. Also turns each job into its turn. Blocking: the worker calls it in
//! `spawn_blocking`.

use crate::error::{ImageError, Result};
use crate::improve::IMPROVE_MIN_TOTAL_MIB;
use crate::ops_types::SendRequest;
use crate::picture::read_reference;
use crate::probe::MemoryProbe;
use crate::seed::new_seed;
use crate::store::Store;
use crate::store_types::{Conversation, Input, TurnKind, TurnStatus, next_turn_id};
use crate::worker_job::{Plan, Prepared, Words, finish, prepare_job, retry_job};
use crate::worker_types::BundleFinder;

/// What the worker was asked to make.
pub(crate) enum Job {
    Send(SendRequest),
    /// Conversation, turn.
    Retry(String, String),
    /// Conversation, turn (`None`: the latest finished picture).
    Improve(String, Option<String>),
    /// Conversation, turn, how many times as wide and tall.
    Upscale(String, String, u32),
}

/// The job's request and turn, and the conversation it goes into (`None`: a new one). Nothing
/// is stored here, so an error leaves no trace.
pub(crate) fn prepare_turn(
    store: &Store,
    job: Job,
    memory: &dyn MemoryProbe,
    improve: &BundleFinder,
) -> Result<(Option<Conversation>, Prepared)> {
    let open = |id: &str| store.open(id, &|_| true, true);
    match job {
        Job::Send(send) => {
            let conversation = send.conversation.as_deref().map(open).transpose()?;
            let prepared = prepare_job(store, &send, conversation.as_ref())?;
            Ok((conversation, prepared))
        }
        Job::Retry(id, turn) => {
            let conversation = open(&id)?;
            let prepared = retry_job(store, &conversation, &turn)?;
            Ok((Some(conversation), prepared))
        }
        Job::Improve(id, turn) => {
            check_improve(memory, improve)?;
            let conversation = open(&id)?;
            let prepared = improve_job(store, &conversation, turn.as_deref())?;
            Ok((Some(conversation), prepared))
        }
        Job::Upscale(id, turn, factor) => {
            let conversation = open(&id)?;
            let prepared = crate::worker_upscale::upscale_job(&conversation, &turn, factor)?;
            Ok((Some(conversation), prepared))
        }
    }
}

/// The card is big enough (else `CardTooSmall`), then the Improve model is there (else what
/// the finder says).
pub(crate) fn check_improve(memory: &dyn MemoryProbe, find: &BundleFinder) -> Result<()> {
    let memory = memory.read().ok_or_else(crate::probe::memory_unavailable)?;
    if memory.vram_total_mib < IMPROVE_MIN_TOTAL_MIB {
        return Err(ImageError::CardTooSmall);
    }
    find().map(|_| ())
}

/// An edit of the picture of `turn` (`None`: the latest finished one) with the words it was
/// made from, at its size, with a new seed.
pub fn improve_job(
    store: &Store,
    conversation: &Conversation,
    turn: Option<&str>,
) -> Result<Prepared> {
    let source = match turn {
        Some(id) => conversation.turns.iter().find(|t| t.id == id),
        None => conversation.latest_result(),
    };
    let source = source.map(|t| conversation.source_of(t));
    let finished = source
        .filter(|t| t.status == TurnStatus::Done)
        .and_then(|t| t.result.as_ref().map(|r| (t, r)));
    let Some((source, result)) = finished else {
        return Err(ImageError::BadRequest(
            "That picture is not finished, so it cannot be improved.".into(),
        ));
    };
    let path = store.picture_path(&conversation.id, &result.file)?;
    let refs = vec![read_reference(&path, source.size)?];
    let inputs = vec![Input::Turn {
        turn: source.id.clone(),
    }];
    let plan = Plan {
        kind: TurnKind::Improve,
        size: source.size,
    };
    let seed = new_seed(&conversation.used_seeds());
    let words = Words {
        prompt: &source.prompt,
        memory: source.memory.clone(),
    };
    let id = next_turn_id(conversation);
    Ok(finish(words, id, plan, refs, inputs, seed, &[]))
}
