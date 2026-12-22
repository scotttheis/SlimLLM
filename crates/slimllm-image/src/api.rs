//! Types and the `ImageEngine` trait (the image design notes `## API`).

use serde::{Deserialize, Serialize};

use crate::{error::Result, plan::Plan, store_types::TurnKind};

pub use slimllm_core::download::Cancel;

/// 19.40 may swap this for core's identical alias.
pub type BoxFut<'a, T> = std::pin::Pin<Box<dyn std::future::Future<Output = T> + Send + 'a>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

/// Already oriented and shrunk by `picture.rs`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RefPicture {
    pub png: Vec<u8>,
    pub size: Size,
}

/// What the engine gets; everything is decided.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    /// Trimmed, otherwise exactly the person's words.
    pub prompt: String,
    /// Empty = new picture; first = the picture being edited.
    pub refs: Vec<RefPicture>,
    pub size: Size,
    pub seed: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Picture {
    pub png: Vec<u8>,
    pub size: Size,
    pub seconds: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Starting,
    Reading,
    Drawing { step: u32, total: u32 },
    Finishing,
}

/// `percent` never goes down within a job.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub phase: Phase,
    pub percent: u8,
}

/// Which model and settings the engine runs with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Variant {
    #[default]
    Normal,
    Improve,
}

impl Variant {
    #[must_use]
    pub fn for_kind(kind: TurnKind) -> Variant {
        match kind {
            TurnKind::Improve => Variant::Improve,
            TurnKind::Create | TurnKind::Edit | TurnKind::Upscale => Variant::Normal,
        }
    }
}

pub trait ImageEngine: Send {
    /// Reads the model in now instead of at the first picture (Load). Nothing is kept.
    fn warm_up<'a>(&'a mut self, _cancel: &'a Cancel) -> BoxFut<'a, Result<()>> {
        Box::pin(async { Ok(()) })
    }
    /// Makes sure the engine runs with `plan` and `variant`; restarts it when either needs
    /// another process.
    fn prepare(&mut self, plan: &Plan, variant: Variant) -> BoxFut<'_, Result<()>>;

    /// Prepare the bundle resolved for this job. Fixed engines can use their usual setup.
    fn prepare_bundle(
        &mut self,
        plan: &Plan,
        variant: Variant,
        _bundle: &crate::ImageBundle,
    ) -> BoxFut<'_, Result<()>> {
        self.prepare(plan, variant)
    }
    fn generate<'a>(
        &'a mut self,
        request: &'a Request,
        cancel: &'a Cancel,
        progress: &'a (dyn Fn(Progress) + Send + Sync),
    ) -> BoxFut<'a, Result<Picture>>;
    /// Process id and program name while running (for the lease).
    fn child(&self) -> Option<(u32, String)>;
    /// Ends the process and waits until it is gone.
    fn stop(&mut self) -> BoxFut<'_, ()>;
}
