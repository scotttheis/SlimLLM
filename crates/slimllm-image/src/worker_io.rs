//! The blocking file work of the worker (runs in `spawn_blocking`).

use crate::api::{Picture, Variant};
use crate::bundle::ImageBundle;
use crate::error::{ImageError, Result};
use crate::improve::ImproveCatalog;
use crate::ops_types::Started;
use crate::plan::Plan;
use crate::store::Store;
use crate::store_types::{Conversation, MadeWith, TurnResult, TurnStatus};
use crate::worker_job::Prepared;

pub(crate) async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| ImageError::Store(e.to_string()))?
}

/// Rule 2: the turn (and its attached pictures) on disk; `failure` ends it as failed.
pub(crate) async fn store_turn(
    store: Store,
    conversation: Option<Conversation>,
    prepared: Prepared,
    failure: Option<String>,
) -> Result<Started> {
    blocking(move || {
        let id = match conversation {
            Some(c) => c.id,
            None => store.create(&prepared.turn.prompt)?.id,
        };
        let turn = prepared.turn.id.clone();
        let started = Started {
            conversation: id.clone(),
            turn: turn.clone(),
        };
        let removed = match &prepared.replaces {
            Some(old) => store.replace_turn(&id, old, &prepared.turn)?,
            None => {
                store.append_turn(&id, &prepared.turn)?;
                None
            }
        };
        let mut failure = failure;
        for (i, source) in prepared.attachments.iter().enumerate() {
            let n = u32::try_from(i + 1).unwrap_or(u32::MAX);
            if let Err(error) = store.save_attachment(&id, &turn, n, source) {
                failure = Some(error.to_string());
                break;
            }
        }
        // Only now: the new turn's attached pictures were copied from the old one's.
        if let Some(old) = &removed {
            store.discard(&id, old, failure.is_none());
        }
        if let Some(text) = failure {
            store.update(&id, |c| {
                c.finish_turn(&turn, TurnStatus::Failed, Some(text.clone()), None, None)
            })?;
        }
        Ok(started)
    })
    .await
}

/// The model id and step count of a picture, read from the catalog its engine setup used.
pub(crate) fn used_by(variant: Variant, bundle: &ImageBundle) -> (String, u32) {
    match variant {
        Variant::Normal => (bundle.id.clone(), bundle.generation.steps),
        // `real_deps` already refused a catalog that does not parse.
        Variant::Improve => ImproveCatalog::built_in()
            .map_or_else(|_| (bundle.id.clone(), 0), |c| (c.id, c.generation.steps)),
    }
}

/// Rule 5: the picture (when there is one), then the turn's end.
pub(crate) async fn finish(
    store: Store,
    target: Started,
    status: TurnStatus,
    error: Option<String>,
    made: Option<(Picture, Plan)>,
    used: (String, u32),
    seed: u32,
) -> Result<()> {
    blocking(move || {
        let (result, made_with) = match &made {
            Some((picture, plan)) => {
                let (file, sha256) =
                    store.save_picture(&target.conversation, &target.turn, &picture.png)?;
                let result = TurnResult {
                    file,
                    width: picture.size.width,
                    height: picture.size.height,
                    sha256,
                };
                (Some(result), Some(made_with(picture, plan, &used, seed)))
            }
            None => (None, None),
        };
        store.update(&target.conversation, |c| {
            c.finish_turn(
                &target.turn,
                status,
                error.clone(),
                result.clone(),
                made_with.clone(),
            )
        })
    })
    .await
}

/// Copies the picture just finished, then any an earlier try left behind. `None` when there
/// is no Output folder; else the new `Status.output_warning`.
pub(crate) async fn copy_finished(store: Store, target: Started) -> Option<Option<String>> {
    blocking(move || {
        let Some(folder) = store.output().folder else {
            return Ok(None);
        };
        let good = match store.copy_out(&target.conversation, &target.turn) {
            Ok(_) => store.copy_unrecorded().failed == 0,
            Err(error) => {
                tracing::warn!(%error, "could not copy the picture to the Output folder");
                false
            }
        };
        let warning = (!good).then(|| {
            format!(
                "Could not copy to {}. It will be copied later.",
                folder.display()
            )
        });
        Ok(Some(warning))
    })
    .await
    .unwrap_or_else(|error| {
        tracing::warn!(%error, "the copy to the Output folder did not run");
        None
    })
}

fn made_with(picture: &Picture, plan: &Plan, used: &(String, u32), seed: u32) -> MadeWith {
    MadeWith {
        engine: slimllm_core::setup::parts().image_engine.release.clone(),
        bundle: used.0.clone(),
        seed,
        steps: used.1,
        strategy: plan.strategy,
        budget_mib: plan.budget_mib,
        seconds: f64::from(picture.seconds),
    }
}
