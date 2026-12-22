//! Log output: stderr by default; `slimllm mcp`, `gui` and `tui` switch it to a file, because
//! MCP hosts own the stdio (stdout carries the protocol) and the apps may have no terminal.
//!
//! Separately, every error-level line, crash and failed command also goes to the error log
//! (`<logs>/errors.log`, see `slimllm_core::errlog`) once [`start_error_log`] has run.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use slimllm_core::errlog::ErrorLog;
use slimllm_core::paths::AppPaths;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::prelude::*;

static LOG_FILE: OnceLock<Mutex<File>> = OnceLock::new();
static ERROR_LOG: OnceLock<ErrorLog> = OnceLock::new();

/// `slimllm errors`: the newest lines of the error log and where it lives.
pub(crate) fn errors_cmd(paths: &AppPaths, lines: usize) -> anyhow::Result<()> {
    let log = slimllm_core::errlog::ErrorLog::open(&paths.logs_dir());
    let text = log.recent(lines);
    if text.is_empty() {
        println!("No errors recorded. (Error log: {})", log.path().display());
    } else {
        println!("{text}\n\n(Error log: {})", log.path().display());
    }
    Ok(())
}

/// Starts logging to stderr, filtered by `RUST_LOG` (default `warn`). Error-level lines are
/// also written to the error log once it is open.
pub fn init() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn"));
    let main = tracing_subscriber::fmt::layer()
        .with_writer(Target)
        .with_ansi(false)
        .with_filter(filter);
    let errors = tracing_subscriber::fmt::layer()
        .with_writer(ErrorTarget)
        .with_ansi(false)
        .with_filter(LevelFilter::ERROR);
    tracing_subscriber::registry()
        .with(main)
        .with(errors)
        .init();
}

/// Opens the error log in `logs_dir` and records panics there. Later calls do nothing.
pub fn start_error_log(logs_dir: &Path) -> &'static ErrorLog {
    ERROR_LOG.get_or_init(|| {
        let log = ErrorLog::open(logs_dir);
        log.install_panic_hook();
        log
    })
}

/// The error log, if [`start_error_log`] ran (it needs the config to know the logs folder).
pub fn error_log() -> Option<&'static ErrorLog> {
    ERROR_LOG.get()
}

/// Sends all later log lines to `path` (appending) instead of stderr.
pub fn to_file(path: &Path) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let file = OpenOptions::new().create(true).append(true).open(path)?;
    let _ = LOG_FILE.set(Mutex::new(file));
    Ok(())
}

struct Target;

pub enum TargetWriter {
    File(&'static Mutex<File>),
    Stderr(std::io::Stderr),
}

impl Write for TargetWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Self::File(file) => file
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .write(buf),
            Self::Stderr(stderr) => stderr.write(buf),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Self::File(file) => file
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .flush(),
            Self::Stderr(stderr) => stderr.flush(),
        }
    }
}

impl<'a> MakeWriter<'a> for Target {
    type Writer = TargetWriter;

    fn make_writer(&'a self) -> Self::Writer {
        match LOG_FILE.get() {
            Some(file) => TargetWriter::File(file),
            None => TargetWriter::Stderr(std::io::stderr()),
        }
    }
}

/// Appends each formatted error line to the error log; drops it while the log is not open.
struct ErrorTarget;

pub struct ErrorWriter(Option<&'static ErrorLog>);

impl Write for ErrorWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let Some(log) = self.0 else {
            return Ok(buf.len());
        };
        if let Ok(mut file) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(log.path())
        {
            file.write_all(buf)?;
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for ErrorTarget {
    type Writer = ErrorWriter;

    fn make_writer(&'a self) -> Self::Writer {
        ErrorWriter(ERROR_LOG.get())
    }
}
