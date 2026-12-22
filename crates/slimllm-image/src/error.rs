//! `ImageError`: the texts are what the person reads.

#[derive(Debug, thiserror::Error)]
pub enum ImageError {
    #[error(transparent)]
    Core(#[from] slimllm_core::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("The image model is not on this PC yet. Get it from the model list first.")]
    NeedsModel,
    #[error("The Improve model is not downloaded yet.")]
    NeedsImproveModel,
    #[error("Improve needs a graphics card with 24 GB.")]
    CardTooSmall,
    #[error("The image engine is not installed yet.")]
    NeedsEngine,
    #[error("Images needs NVIDIA's CUDA libraries ({0} missing). Download them once in Setup.")]
    NeedsCuda(String),
    #[error("{0}")]
    GpuBusy(String),
    #[error(
        "The graphics card has only {} free. Close other programs that use it, then press Retry.",
        gb(.free_mib)
    )]
    TooLittleVram { free_mib: u32 },
    #[error(
        "This PC has only {} of memory free. Close other programs, then press Retry.",
        gb(.free_mib)
    )]
    TooLittleRam { free_mib: u32 },
    #[error(
        "This picture ({width}x{height}) does not fit in the free graphics memory. Ask for a smaller one, or close other programs."
    )]
    TooBig { width: u32, height: u32 },
    #[error("'{name}' could not be opened as a picture: {reason}")]
    BadPicture { name: String, reason: String },
    #[error("{0}")]
    BadRequest(String),
    #[error("A picture is already being made. Wait for it or press Stop.")]
    Busy,
    #[error("Pick an Output folder first.")]
    NoOutput,
    #[error("Stopped.")]
    Cancelled,
    #[error("The image engine failed: {0}")]
    Engine(String),
    #[error("{0}")]
    Store(String),
}

/// `2048` MiB as "2.0 GB".
fn gb(mib: &u32) -> String {
    format!("{:.1} GB", f64::from(*mib) / 1024.0)
}

pub type Result<T> = std::result::Result<T, ImageError>;
