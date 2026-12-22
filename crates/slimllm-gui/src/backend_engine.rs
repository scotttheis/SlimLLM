//! Keeps this PC's engine up while the window is open: it is started when the app opens and
//! again whenever it stops answering (a crash, `slimllm stop`, Audio giving the GPU back).
//! Nothing is said about it unless a start fails (the project plan task 13.1). An engine on another
//! PC is never started.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use slimllm_core::engine::RouterClient;
use tokio::task::JoinHandle;

use super::{Backend, ReplySender};
use crate::StartEngineHook;
use crate::engine_state::EngineEvent;
use crate::state::{GuiState, Reply};

/// How often the engine is looked at.
const CHECK_EVERY: Duration = Duration::from_secs(5);
/// The shortest time between two starts the app makes by itself.
const RETRY_GAP: Duration = Duration::from_secs(60);

/// Only an engine on this PC is the app's to start, and only with a way to start it.
pub(crate) fn manages(base_url: &str, has_hook: bool) -> bool {
    has_hook && super::exit::is_local(base_url)
}

/// True while Audio holds the GPU, so the engine must stay off.
pub type LeaseHeld = Arc<dyn Fn() -> bool + Send + Sync>;

pub struct Keeper {
    /// Starts the engine; `None` means the app never does.
    pub hook: Option<StartEngineHook>,
    /// Stops the engine for good when the app closes.
    pub stop_hook: Option<StartEngineHook>,
    pub lease_held: LeaseHeld,
    /// Named in the failure message.
    pub engine_log: PathBuf,
    pub check_every: Duration,
    pub retry_gap: Duration,
    /// The running check (and start).
    task: Option<JoinHandle<()>>,
    checked_at: Option<Instant>,
    /// When the last start began.
    tried_at: Option<Instant>,
}

impl Default for Keeper {
    fn default() -> Self {
        Self {
            hook: None,
            stop_hook: None,
            lease_held: Arc::new(|| false),
            engine_log: PathBuf::new(),
            check_every: CHECK_EVERY,
            retry_gap: RETRY_GAP,
            task: None,
            checked_at: None,
            tried_at: None,
        }
    }
}

impl Keeper {
    fn running(&self) -> bool {
        self.task.as_ref().is_some_and(|task| !task.is_finished())
    }

    /// Whether the app may start the engine by itself at `now`.
    fn may_try(&self, now: Instant) -> bool {
        self.tried_at
            .is_none_or(|at| now.saturating_duration_since(at) >= self.retry_gap)
    }

    pub(super) fn stop(&mut self) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
    }
}

impl Backend {
    /// Called before every frame, also while the window is hidden. Returns when to look
    /// again, or `None` if the engine is not the app's to start.
    pub fn engine_tick(&mut self, state: &mut GuiState) -> Option<Duration> {
        if !state.engine.managed || self.engine.hook.is_none() {
            return None;
        }
        let every = self.engine.check_every;
        let now = Instant::now();
        let due = self
            .engine
            .checked_at
            .is_none_or(|at| now.saturating_duration_since(at) >= every);
        if due && !self.engine.running() && !engine_in_use(state) {
            // After a failure only the Retry button starts it again.
            let may_start = !state.setup.chat_engine_needs_setup()
                && state.engine.failure.is_none()
                && self.engine.may_try(now);
            self.check_engine(may_start);
        }
        Some(every)
    }

    /// The Retry button.
    pub(super) fn retry_engine(&mut self, state: &mut GuiState) {
        if self.engine.running() || engine_in_use(state) {
            return;
        }
        state.engine.failure = None;
        self.check_engine(true);
    }

    fn check_engine(&mut self, may_start: bool) {
        let Some(hook) = self.engine.hook.clone() else {
            return;
        };
        self.engine.checked_at = Some(Instant::now());
        let check = Check {
            router: self.router.clone(),
            hook,
            lease_held: self.engine.lease_held.clone(),
            engine_log: self.engine.engine_log.clone(),
            tx: self.tx.clone(),
        };
        self.engine.task = Some(self.rt.spawn(check.run(may_start)));
    }

    /// Follow-up work for an engine report, after the state has taken it in.
    pub(super) fn after_engine_event(&mut self, state: &mut GuiState, event: &EngineEvent) {
        match event {
            EngineEvent::Starting => self.engine.tried_at = Some(Instant::now()),
            EngineEvent::Started => self.fetch_models(state),
            // The list failed while the engine was away; read it now that it answers.
            EngineEvent::Up if state.model_list.error.is_some() => self.fetch_models(state),
            EngineEvent::Up | EngineEvent::Away | EngineEvent::Failed(_) => {}
        }
    }
}

/// Another part of the app is stopping or starting the engine; two starts must not overlap.
fn engine_in_use(state: &GuiState) -> bool {
    #[cfg(feature = "audio")]
    if state.audio.busy {
        return true;
    }
    state.model_list.folder_busy
}

/// One look at the engine, off the window thread.
struct Check {
    router: Arc<RouterClient>,
    hook: StartEngineHook,
    lease_held: LeaseHeld,
    engine_log: PathBuf,
    tx: ReplySender,
}

impl Check {
    async fn run(self, may_start: bool) {
        let report = |event| {
            self.tx.send(0, Reply::Engine(event));
        };
        if self.lease_held().await {
            return report(EngineEvent::Away);
        }
        if self.router.healthy().await {
            return report(EngineEvent::Up);
        }
        if !may_start {
            return report(EngineEvent::Away);
        }
        report(EngineEvent::Starting);
        let hook = self.hook.clone();
        let outcome = match tokio::task::spawn_blocking(move || hook()).await {
            Ok(result) => result,
            Err(error) => Err(error.to_string()),
        };
        let error = match outcome {
            Ok(()) if self.router.healthy().await => return report(EngineEvent::Started),
            Ok(()) => {
                "the engine was started, but nothing answers at the app's server address".to_owned()
            }
            Err(error) => error,
        };
        // Audio may have taken the GPU while the engine was starting: not a failure.
        if self.lease_held().await {
            return report(EngineEvent::Away);
        }
        report(EngineEvent::Failed(format!(
            "{error}\nEngine log: {}",
            self.engine_log.display()
        )));
    }

    async fn lease_held(&self) -> bool {
        let held = self.lease_held.clone();
        tokio::task::spawn_blocking(move || held())
            .await
            .unwrap_or(false)
    }
}

#[cfg(test)]
#[path = "backend_engine_tests.rs"]
mod tests;
