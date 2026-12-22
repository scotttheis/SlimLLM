use std::path::PathBuf;
use thiserror::Error;

/// Errors returned by the shared SlimLLM library.
#[derive(Debug, Error)]
pub enum Error {
    /// An operating-system I/O operation failed.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// An operation failed with a user-readable message.
    #[error("{0}")]
    Message(String),

    /// The configuration file declares a version this application cannot read.
    #[error("unsupported config_version {found}; supported version is {supported}")]
    UnsupportedConfigVersion { found: i64, supported: i64 },

    /// A configuration file could not be read.
    #[error("failed to read configuration file '{path}': {source}")]
    ConfigFileRead {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

/// The shared result type for SlimLLM library operations.
pub type Result<T> = std::result::Result<T, Error>;
