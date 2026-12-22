//! Rules 1 and 2 of a job: what it needs is checked and its turn is saved as running.

use std::path::PathBuf;
use std::sync::{Arc, PoisonError};

use crate::api::{Cancel, Request, Size, Variant};
use crate::bundle::ImageBundle;
use crate::error::{ImageError, Result};
use crate::ops_types::{Started, State};
use crate::store_types::TurnStatus;
use crate::worker::Worker;
use crate::worker_improve::{Job, prepare_turn};
use crate::worker_io::{blocking, store_turn};

/// A job that passed rules 1 and 2.
pub(crate) struct Ready {
    pub(crate) started: Started,
    pub(crate) cancel: Cancel,
    pub(crate) work: Work,
}

// One is built per job and used at once, so its size does not matter.
#[allow(clippy::large_enum_variant)]
pub(crate) enum Work {
    Make {
        request: Request,
        bundle: ImageBundle,
        variant: Variant,
    },
    Upscale {
        source: PathBuf,
        target: Size,
    },
}

impl Worker {
    /// Rules 1 and 2: check, then save the turn as running.
    pub(crate) async fn begin(&mut self, job: Job) -> Result<Ready> {
        let store = self.store.clone();
        let memory = Arc::clone(&self.deps.memory);
        let improve = Arc::clone(&self.deps.improve_finder);
        let (conversation, prepared) =
            blocking(move || prepare_turn(&store, job, &*memory, &improve)).await?;
        let source = crate::worker_upscale::source_picture(&self.store, &conversation, &prepared)?;
        let target = prepared.turn.size;
        // Upscaling needs neither the picture engine nor its model.
        let variant = Variant::for_kind(prepared.turn.kind);
        let checked = match source {
            Some(_) => Ok(None),
            None => self.check_ready(variant).map(Some),
        };
        let failure = checked.as_ref().err().map(ToString::to_string);
        let request = prepared.request.clone();
        let started = store_turn(self.store.clone(), conversation, prepared, failure).await?;
        let bundle = match checked {
            Ok(bundle) => bundle,
            Err(error) => {
                self.update(|s| s.last = Some((started, TurnStatus::Failed)));
                return Err(error);
            }
        };
        let cancel = Cancel::new();
        *self.cancel.lock().unwrap_or_else(PoisonError::into_inner) = cancel.clone();
        self.update(|s| {
            s.state = State::Working;
            s.current = Some(started.clone());
            s.progress = None;
        });
        let work = match (source, bundle) {
            (Some(source), _) => Work::Upscale { source, target },
            (None, Some(bundle)) => Work::Make {
                request,
                bundle,
                variant,
            },
            (None, None) => return Err(ImageError::NeedsModel),
        };
        Ok(Ready {
            started,
            cancel,
            work,
        })
    }
}
