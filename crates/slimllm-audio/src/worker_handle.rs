//! The caller's side of a running worker.

use super::*;

pub struct WorkerHandle {
    pub(super) commands: Sender<WorkerCmd>,
    pub(super) events: Receiver<WorkerEvent>,
    pub(super) live_audio: Receiver<LiveLine>,
    pub(super) live_sender: LiveSender,
    pub(super) cancel: Cancel,
    pub(super) busy: Arc<AtomicBool>,
    pub(super) signal_gate: Arc<Mutex<()>>,
    pub(super) thread: Option<JoinHandle<Option<Box<dyn SpeechEngine>>>>,
}

impl WorkerHandle {
    pub fn send(&self, command: WorkerCmd) -> Result<(), mpsc::SendError<WorkerCmd>> {
        let cancels_line = matches!(&command, WorkerCmd::Stop | WorkerCmd::Shutdown);
        let starts_job = matches!(&command, WorkerCmd::Start(_));
        let gate = match self.signal_gate.lock() {
            Ok(gate) => Some(gate),
            Err(_) => {
                tracing::error!("worker control lock is poisoned");
                None
            }
        };
        if starts_job {
            self.busy.store(true, Ordering::SeqCst);
        }
        let result = self.commands.send(command);
        if cancels_line {
            self.cancel.cancel();
        }
        if result.is_err() && starts_job {
            self.busy.store(false, Ordering::SeqCst);
        }
        drop(gate);
        result
    }

    #[must_use]
    pub fn events(&self) -> &Receiver<WorkerEvent> {
        &self.events
    }

    #[must_use]
    pub fn live_audio(&self) -> &Receiver<LiveLine> {
        &self.live_audio
    }

    /// Starts a new live channel and returns its receiver for a `LivePlayer`. Lines already
    /// handed to an earlier receiver stay there, so a new Live Stream never begins with lines
    /// left over from a stopped one (15.5). Call it while the worker is idle.
    pub fn take_live_audio(&mut self) -> Receiver<LiveLine> {
        let (sender, receiver) = mpsc::sync_channel(1);
        match self.live_sender.lock() {
            Ok(mut current) => *current = sender,
            Err(poisoned) => *poisoned.into_inner() = sender,
        }
        let (disconnected, replacement) = mpsc::channel();
        drop(disconnected);
        self.live_audio = replacement;
        receiver
    }

    /// Lets the GUI block book-wide operations while a generation job is active or paused.
    #[must_use]
    pub fn is_busy(&self) -> bool {
        self.busy.load(Ordering::SeqCst)
    }

    pub fn shutdown(mut self) {
        drop(self.shutdown_inner());
    }

    /// Stops the worker and returns its engine (None if the worker had failed), so the
    /// engine can serve another book without being loaded again.
    #[must_use]
    pub fn shutdown_and_take_engine(mut self) -> Option<Box<dyn SpeechEngine>> {
        self.shutdown_inner()
    }

    fn shutdown_inner(&mut self) -> Option<Box<dyn SpeechEngine>> {
        let thread = self.thread.take()?;
        if let Err(error) = self.send(WorkerCmd::Shutdown) {
            tracing::debug!(%error, "generation worker had already stopped");
        }
        match thread.join() {
            Ok(engine) => engine,
            Err(_) => {
                tracing::error!("generation worker thread exited unexpectedly");
                None
            }
        }
    }
}

impl Drop for WorkerHandle {
    fn drop(&mut self) {
        drop(self.shutdown_inner());
    }
}
