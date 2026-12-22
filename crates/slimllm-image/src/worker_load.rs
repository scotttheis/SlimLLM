//! Loading the model ahead of a picture (the window's Load button and `image_load`).

use tokio::sync::{mpsc, oneshot};

use crate::api::{Cancel, Variant};
use crate::bundle::ImageBundle;
use crate::error::{ImageError, Result};
use crate::ops_types::State;
use crate::worker::Worker;
use crate::worker_types::Command;

impl Worker {
    pub(crate) async fn select_model(&mut self, id: &str) -> Result<()> {
        use crate::own_models;

        let data = self.deps.paths.data_dir().to_path_buf();
        own_models::validate_selection(&data, id)?;
        let current = own_models::selected(&data).unwrap_or_default();
        if current != id {
            self.release().await?;
            own_models::select(&data, id)?;
        }
        Ok(())
    }

    /// Takes the GPU as a picture does (rules 1-3) and starts the engine; true when a
    /// shutdown came in meanwhile. A release or shutdown ends the loading at once.
    pub(crate) async fn load(
        &mut self,
        reply: oneshot::Sender<Result<()>>,
        rx: &mut mpsc::Receiver<Command>,
    ) -> bool {
        let bundle = match self.check_ready(Variant::Normal) {
            Ok(bundle) => bundle,
            Err(error) => {
                let _ = reply.send(Err(error));
                return false;
            }
        };
        self.update(|s| s.state = State::Loading);
        // Not interruptible: a half taken GPU would leave Chat off.
        if let Err(error) = self.own_lease(&bundle.id).await {
            self.update(|s| s.state = State::Idle);
            let _ = reply.send(Err(error));
            return false;
        }
        let mut shutdown = false;
        let mut release: Option<oneshot::Sender<Result<()>>> = None;
        let mut own_keep = self.own_keep;
        // None: interrupted.
        let outcome = {
            let start = self.warm(&bundle);
            tokio::pin!(start);
            loop {
                tokio::select! {
                    done = &mut start => break Some(done),
                    command = rx.recv() => match command {
                        Some(
                            Command::Send(_, reply)
                            | Command::Retry { reply, .. }
                            | Command::Improve { reply, .. }
                            | Command::Upscale { reply, .. },
                        ) => {
                            let _ = reply.send(Err(ImageError::Busy));
                        }
                        Some(Command::Load(reply) | Command::Select(_, reply)) => {
                            let _ = reply.send(Err(ImageError::Busy));
                        }
                        Some(Command::Release(reply)) => {
                            release = Some(reply);
                            break None;
                        }
                        Some(Command::Keep(minutes)) => own_keep = minutes,
                        Some(Command::Shutdown) | None => {
                            shutdown = true;
                            break None;
                        }
                    },
                }
            }
        };
        self.own_keep = own_keep;
        let result = match outcome {
            Some(Ok(())) => {
                self.pinned = true;
                self.update(|s| s.state = State::Idle);
                Ok(())
            }
            failed => {
                let given = self.release().await;
                if let Err(error) = &given {
                    tracing::warn!(%error, "could not give the GPU back after loading");
                }
                if let Some(release) = release {
                    let _ = release.send(given);
                }
                failed.unwrap_or(Err(ImageError::Cancelled))
            }
        };
        let _ = reply.send(result);
        shutdown
    }

    async fn warm(&mut self, bundle: &ImageBundle) -> Result<()> {
        tracing::debug!(model = %bundle.id, "loading the picture model");
        let memory = self.read_memory()?;
        let (chosen, memory) = self.choose(memory, Variant::Normal, bundle).await?;
        self.start(&chosen, &memory, Variant::Normal, bundle)
            .await?;
        // Running is not loaded yet.
        self.update(|s| s.loaded = false);
        self.deps.engine.warm_up(&Cancel::new()).await?;
        self.update(|s| s.loaded = true);
        Ok(())
    }
}
