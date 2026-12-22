//! What the window knows about first-run setup (task 18.1): whether the chat engine and a chat
//! model are there, the starter model the user picked, and a running download. The work is
//! `slimllm_core::setup` (run by `backend_setup.rs`); the panel is `view_setup.rs`.

use slimllm_core::setup::{SetupStatus, Step};

#[derive(Debug, Default)]
pub struct SetupUi {
    /// The app can install things (it runs on this PC with its own config).
    pub available: bool,
    pub status: Option<SetupStatus>,
    /// Memory of the first NVIDIA card, for the recommendation.
    pub vram_mib: Option<u64>,
    pub running: bool,
    pub step: Option<Step>,
    /// Why the last download stopped, in plain words.
    pub error: Option<String>,
    /// "Not now": hidden until the app opens again.
    pub hidden: bool,
    /// The running (or last failed) download is Audio's graphics card libraries (task 18.5):
    /// its progress shows in the Audio card, not in the first-run panel.
    pub audio_gpu_job: bool,
    /// The running (or last failed) download is for Images (its engine and/or NVIDIA's
    /// libraries): its progress shows in Images' right bar.
    pub image_job: bool,
}

/// What the backend reports about setup.
#[derive(Debug)]
pub enum SetupReply {
    Status(Box<SetupStatus>, Option<u64>),
    Step(Step),
    /// The download ended: done, or why not (`None` when the user stopped it).
    Finished(Result<(), Option<String>>),
}

/// What the panel asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetupAction {
    /// Look again at what is installed.
    Check,
    /// Download the engine (when missing).
    Start,
    /// Download NVIDIA's libraries Audio needs on the graphics card.
    AudioGpu,
    /// Download what Images lacks: its engine and/or NVIDIA's libraries (the same installs as
    /// `setup_install image_engine=true` / `audio_gpu=true`).
    Images {
        engine: bool,
        cuda: bool,
    },
    Cancel,
}

impl SetupUi {
    /// The panel shows while something is missing, a download runs, or one failed.
    #[must_use]
    pub fn shown(&self) -> bool {
        let chat_job =
            !self.audio_gpu_job && !self.image_job && (self.running || self.error.is_some());
        self.available
            && !self.hidden
            && (chat_job || self.engine_missing() || self.runtime_missing())
    }

    /// Bytes of NVIDIA's libraries to offer under Audio's GPU choice; `None` when they are
    /// there, cannot be downloaded here, or the app cannot install things.
    #[must_use]
    pub fn audio_gpu_offer(&self) -> Option<u64> {
        let gpu = &self.status.as_ref()?.audio_gpu;
        (self.available
            && gpu.source == slimllm_core::setup::CudaSource::Missing
            && gpu.download_available)
            .then_some(gpu.download_bytes)
    }

    /// Marks a started download of Audio's graphics card libraries.
    pub fn started_audio_gpu(&mut self) {
        self.started();
        self.audio_gpu_job = true;
    }

    /// Marks a started download for Images.
    pub fn started_image(&mut self) {
        self.started();
        self.image_job = true;
    }

    /// Wait for local setup to check the engine and install anything it needs.
    pub(crate) fn chat_engine_needs_setup(&self) -> bool {
        self.available && (self.status.is_none() || self.engine_missing() || self.runtime_missing())
    }

    /// The engine is missing, so the engine's own start failure says nothing new.
    #[must_use]
    pub fn engine_missing(&self) -> bool {
        self.status
            .as_ref()
            .is_some_and(|s| s.engine == slimllm_core::setup::EngineSource::Missing)
    }

    /// Windows lacks the Visual C++ runtime the engine needs.
    #[must_use]
    pub fn runtime_missing(&self) -> bool {
        self.status
            .as_ref()
            .is_some_and(|s| !s.runtime_missing.is_empty())
    }

    /// Bytes the Download button would fetch: the engine, when it is missing.
    #[must_use]
    pub fn download_bytes(&self) -> u64 {
        self.status.as_ref().map_or(0, |s| s.engine_download_bytes)
    }

    /// The Download button's work, or `None` when nothing would be fetched.
    #[must_use]
    pub fn start_action(&self) -> Option<SetupAction> {
        (self.download_bytes() > 0).then_some(SetupAction::Start)
    }

    /// Marks a started download (the panel shows progress at once).
    pub fn started(&mut self) {
        self.running = true;
        self.error = None;
        self.step = None;
        self.audio_gpu_job = false;
        self.image_job = false;
    }

    pub fn on_reply(&mut self, reply: SetupReply) {
        match reply {
            SetupReply::Status(status, vram) => {
                self.status = Some(*status);
                self.vram_mib = vram;
            }
            SetupReply::Step(step) => self.step = Some(step),
            SetupReply::Finished(result) => {
                self.running = false;
                self.step = None;
                self.error = match result {
                    Ok(()) => None,
                    Err(None) => {
                        Some("Stopped. Download again to carry on where it stopped.".to_owned())
                    }
                    Err(Some(error)) => Some(error),
                };
            }
        }
    }
}

#[cfg(test)]
#[path = "setup_ui_tests.rs"]
mod tests;
