//! The background worker: one task, one job at a time (the image design notes "Worker rules" 1-5).
//! Recovery from running out of memory is in `worker_recovery.rs`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use slimllm_core::engine::handoff::BoxFut;
use slimllm_core::engine::handoff::{self, TakenGpu};
use slimllm_core::engine::lease::{self, Owner};
use tokio::sync::{mpsc, oneshot, watch};

use crate::api::{Cancel, Variant};
use crate::bundle::ImageBundle;
use crate::error::{ImageError, Result};
use crate::ops_types::{Started, State, Status};
use crate::plan::Plan;
use crate::store::Store;
use crate::store_types::TurnStatus;
use crate::worker_begin::{Ready, Work};
use crate::worker_improve::Job;
use crate::worker_io::{copy_finished, finish, used_by};
pub use crate::worker_types::{
    BundleFinder, Command, CudaCheck, ImageDeps, KEEP_LOADED, ProgramFinder, WorkerHandle,
    idle_time, real_bundle_finder,
};

/// Starts the worker task on `rt`.
#[must_use]
pub fn spawn(rt: &tokio::runtime::Handle, deps: ImageDeps) -> WorkerHandle {
    let find = real_bundle_finder(&deps.paths, &deps.bundle_models_dir);
    spawn_with(rt, deps, find)
}

/// [`spawn`] with the model lookup replaced (tests: the real model is 24 GB).
pub(crate) fn spawn_with(
    rt: &tokio::runtime::Handle,
    deps: ImageDeps,
    find: BundleFinder,
) -> WorkerHandle {
    let store = Store::new(deps.paths.data_dir().join("images"));
    let (status_tx, status) = watch::channel(Status::default());
    let (tx, rx) = mpsc::channel(8);
    let cancel = Arc::new(Mutex::new(Cancel::new()));
    let worker = Worker {
        deps,
        store: store.clone(),
        status_tx: Arc::new(status_tx),
        cancel: Arc::clone(&cancel),
        taken: None,
        pinned: false,
        own_keep: None,
        running_plan: None,
        running_model: None,
        find,
    };
    rt.spawn(worker.run(rx));
    WorkerHandle {
        store,
        status,
        tx,
        cancel,
    }
}

pub(crate) struct Worker {
    pub(crate) deps: ImageDeps,
    pub(crate) store: Store,
    pub(crate) status_tx: Arc<watch::Sender<Status>>,
    pub(crate) cancel: Arc<Mutex<Cancel>>,
    pub(crate) taken: Option<TakenGpu>,
    /// Loaded on request: kept until released, not given back when idle (like Chat's model).
    pub(crate) pinned: bool,
    /// This program's own "Keep loaded" minutes, over the person's box.
    pub(crate) own_keep: Option<u32>,
    pub(crate) running_plan: Option<Plan>,
    pub(crate) running_model: Option<(Variant, String)>,
    find: BundleFinder,
}

/// How often a loaded model checks that nobody released the graphics card by force.
const PINNED_CHECK: Duration = Duration::from_secs(2);

impl Worker {
    pub(crate) fn update(&self, f: impl FnOnce(&mut Status)) {
        self.status_tx.send_modify(f);
    }

    async fn run(mut self, mut rx: mpsc::Receiver<Command>) {
        let clock = Arc::clone(&self.deps.clock);
        let mut timer: Option<BoxFut<'_, ()>> = None;
        loop {
            let command = match timer.as_mut() {
                Some(idle) => tokio::select! {
                    () = idle => {
                        timer = None;
                        if self.pinned && self.lease_is_ours() {
                            timer = Some(clock.sleep(PINNED_CHECK));
                            continue;
                        }
                        if let Err(error) = self.release().await {
                            tracing::warn!(%error, "could not give the GPU back when idle");
                        }
                        continue;
                    }
                    command = rx.recv() => command,
                },
                None => rx.recv().await,
            };
            // A new command (job or not) ends the idle wait; a job starts it again.
            timer = None;
            let shutdown = match command {
                Some(Command::Send(request, reply)) => {
                    self.handle(Job::Send(request), reply, &mut rx).await
                }
                Some(Command::Retry {
                    conversation,
                    turn,
                    reply,
                }) => {
                    self.handle(Job::Retry(conversation, turn), reply, &mut rx)
                        .await
                }
                Some(Command::Improve {
                    conversation,
                    turn,
                    reply,
                }) => {
                    self.handle(Job::Improve(conversation, turn), reply, &mut rx)
                        .await
                }
                Some(Command::Upscale {
                    conversation,
                    turn,
                    factor,
                    reply,
                }) => {
                    self.handle(Job::Upscale(conversation, turn, factor), reply, &mut rx)
                        .await
                }
                Some(Command::Release(reply)) => {
                    let _ = reply.send(self.release().await);
                    false
                }
                Some(Command::Load(reply)) => self.load(reply, &mut rx).await,
                Some(Command::Select(id, reply)) => {
                    let _ = reply.send(self.select_model(&id).await);
                    false
                }
                Some(Command::Keep(minutes)) => {
                    self.own_keep = minutes;
                    false
                }
                Some(Command::Shutdown) | None => true,
            };
            if shutdown {
                break;
            }
            // A job that left no engine behind has nothing to keep.
            let idle = idle_time(&self.deps.paths, self.deps.idle_release, self.own_keep);
            let keep = idle == KEEP_LOADED;
            // A number of the caller's own also ends a Load that would have stayed.
            if self.own_keep.is_some_and(|minutes| minutes > 0) {
                self.pinned = false;
            }
            self.pinned = (self.pinned || keep) && self.deps.engine.child().is_some();
            if self.taken.is_some() {
                if self.pinned {
                    timer = Some(clock.sleep(PINNED_CHECK));
                } else if keep || idle.is_zero() {
                    if let Err(error) = self.release().await {
                        tracing::warn!(%error, "could not give the GPU back after the job");
                    }
                } else {
                    timer = Some(clock.sleep(idle));
                }
            }
        }
        if let Err(error) = self.release().await {
            tracing::warn!(%error, "could not give the GPU back at shutdown");
        }
    }

    /// Runs one job; true when a shutdown came in meanwhile.
    async fn handle(
        &mut self,
        job: Job,
        reply: oneshot::Sender<Result<Started>>,
        rx: &mut mpsc::Receiver<Command>,
    ) -> bool {
        let ready = match self.begin(job).await {
            Ok(ready) => ready,
            Err(error) => {
                let _ = reply.send(Err(error));
                return false;
            }
        };
        let _ = reply.send(Ok(ready.started.clone()));
        let cancel = ready.cancel.clone();
        let mut shutdown = false;
        let mut release: Option<oneshot::Sender<Result<()>>> = None;
        let mut own_keep = self.own_keep;
        {
            let job = self.job(ready);
            tokio::pin!(job);
            loop {
                tokio::select! {
                    () = &mut job => break,
                    command = rx.recv(), if !shutdown => match command {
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
                            if release.is_some() {
                                let _ = reply.send(Err(ImageError::Busy));
                            } else {
                                release = Some(reply);
                                cancel.cancel();
                            }
                        }
                        Some(Command::Keep(minutes)) => own_keep = minutes,
                        Some(Command::Shutdown) | None => {
                            shutdown = true;
                            cancel.cancel();
                        }
                    },
                }
            }
        }
        self.own_keep = own_keep;
        if let Some(reply) = release {
            let _ = reply.send(self.release().await);
        }
        shutdown
    }

    /// Rule 1: engine, model, CUDA libraries.
    pub(crate) fn check_ready(&self, variant: Variant) -> Result<ImageBundle> {
        if (self.deps.engine_program)().is_none() {
            return Err(ImageError::NeedsEngine);
        }
        let bundle = match variant {
            Variant::Normal => (self.find)()?,
            Variant::Improve => (self.deps.improve_finder)()?,
        };
        (self.deps.cuda_ok)().map_err(ImageError::NeedsCuda)?;
        Ok(bundle)
    }

    /// Rules 3-5 and the end of the turn.
    async fn job(&mut self, ready: Ready) {
        let Ready {
            started,
            cancel,
            work,
        } = ready;
        let (request, bundle, variant) = match work {
            Work::Upscale { source, target } => {
                return self.enlarge(started, source, target, cancel).await;
            }
            Work::Make {
                request,
                bundle,
                variant,
            } => (request, bundle, variant),
        };
        let outcome = self.make(&request, &bundle, &cancel, variant).await;
        let (status, error, made) = match outcome {
            Ok((picture, plan)) => (TurnStatus::Done, None, Some((picture, plan))),
            Err(ImageError::Cancelled) => (TurnStatus::Stopped, None, None),
            // Whatever the engine did after the person pressed Stop (even being killed).
            Err(error) if cancel.is_cancelled() => {
                tracing::warn!(%error, "the picture job ended with an error after Stop");
                (TurnStatus::Stopped, None, None)
            }
            Err(other) => (TurnStatus::Failed, Some(other.to_string()), None),
        };
        let saved = finish(
            self.store.clone(),
            started.clone(),
            status,
            error,
            made,
            used_by(variant, &bundle),
            request.seed,
        )
        .await;
        self.ended(started, status, saved).await;
    }

    /// After the turn is saved: the copy to the Output folder and the new status.
    pub(crate) async fn ended(&mut self, started: Started, status: TurnStatus, saved: Result<()>) {
        let status = match saved {
            Ok(()) => status,
            Err(error) => {
                tracing::error!(%error, "could not save the finished turn");
                TurnStatus::Failed
            }
        };
        // A failed copy never fails the picture.
        let copied = if status == TurnStatus::Done {
            copy_finished(self.store.clone(), started.clone()).await
        } else {
            None
        };
        let loaded = self.deps.engine.child().is_some();
        self.update(|s| {
            if let Some(warning) = copied {
                s.output_warning = warning;
            }
            s.state = State::Idle;
            s.current = None;
            s.progress = None;
            s.last = Some((started, status));
            s.loaded = loaded;
        });
    }

    /// The lease file still names this program as the Images owner.
    pub(crate) fn lease_is_ours(&self) -> bool {
        lease::read_lease(&self.deps.paths).is_some_and(|l| {
            l.pid == std::process::id() && Owner::from_str(&l.owner) == Some(Owner::Images)
        })
    }

    /// Rule 3: the lease is ours, or take the GPU from Chat.
    pub(crate) async fn own_lease(&mut self, model: &str) -> Result<()> {
        if self.taken.is_some() && self.lease_is_ours() {
            return Ok(());
        }
        if self.taken.take().is_some() {
            self.deps.engine.stop().await;
            self.running_plan = None;
            self.update(|s| {
                s.holds_gpu = false;
                s.loaded = false;
                s.plan = None;
                s.memory = None;
            });
        }
        let taken = handoff::take_gpu(
            &*self.deps.host,
            &*self.deps.gpu,
            &self.deps.paths,
            Owner::Images,
            model,
        )
        .await
        .map_err(|e| ImageError::GpuBusy(e.to_string()))?;
        self.taken = Some(taken);
        self.update(|s| s.holds_gpu = true);
        Ok(())
    }

    /// Stops the engine and gives the GPU back to Chat.
    pub(crate) async fn release(&mut self) -> Result<()> {
        self.update(|s| s.state = State::Releasing);
        self.pinned = false;
        self.deps.engine.stop().await;
        self.running_plan = None;
        let result = match self.taken.take() {
            Some(taken) => handoff::give_back(
                taken,
                &*self.deps.host,
                &*self.deps.gpu,
                &*self.deps.clock,
                &self.deps.paths,
            )
            .await
            .map(|_| ()),
            None => Ok(()),
        };
        self.update(|s| {
            s.state = State::Idle;
            s.holds_gpu = false;
            s.loaded = false;
            s.plan = None;
            s.memory = None;
        });
        Ok(result?)
    }
}
