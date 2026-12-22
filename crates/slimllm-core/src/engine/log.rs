//! Engine output capture: every line goes to a log file and the newest lines stay in memory
//! for error messages.

use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};
use tokio::task::JoinHandle;

use crate::paths::ensure_dir;
use crate::{Error, Result};

/// Lines kept in memory.
pub const RING_LINES: usize = 500;
/// Lines quoted in error messages and crash states.
pub const ERROR_LINES: usize = 20;

#[derive(Default)]
pub struct LogSink {
    file: Mutex<Option<File>>,
    ring: Mutex<VecDeque<String>>,
}

impl LogSink {
    /// Opens (appending) the log file; creates its folder if needed.
    pub fn open_file(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            ensure_dir(dir)?;
        }
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|error| {
                Error::Message(format!(
                    "cannot open engine log file '{}': {error}",
                    path.display()
                ))
            })?;
        *self.file.lock().unwrap_or_else(PoisonError::into_inner) = Some(file);
        Ok(())
    }

    pub fn push(&self, line: &str) {
        if let Some(file) = self
            .file
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_mut()
        {
            // A full disk must not stop the engine; the in-memory copy still works.
            let _ = writeln!(file, "{line}");
        }
        let mut ring = self.ring.lock().unwrap_or_else(PoisonError::into_inner);
        if ring.len() == RING_LINES {
            ring.pop_front();
        }
        ring.push_back(line.to_owned());
    }

    /// The newest `count` lines, oldest first.
    pub fn last_lines(&self, count: usize) -> Vec<String> {
        let ring = self.ring.lock().unwrap_or_else(PoisonError::into_inner);
        ring.iter()
            .skip(ring.len().saturating_sub(count))
            .cloned()
            .collect()
    }
}

/// Copies `reader` line by line into `sink` until end of stream. Non-UTF-8 bytes are
/// replaced rather than dropping the line.
pub fn pump(reader: impl AsyncRead + Unpin + Send + 'static, sink: Arc<LogSink>) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut reader = BufReader::new(reader);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match reader.read_until(b'\n', &mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(_) => sink.push(String::from_utf8_lossy(&buf).trim_end()),
            }
        }
    })
}

/// Formats lines for an error message.
pub fn format_lines(lines: &[String]) -> String {
    if lines.is_empty() {
        return "(the engine printed nothing)".to_owned();
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::{LogSink, RING_LINES};

    #[test]
    fn ring_keeps_newest_lines_and_file_gets_all() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("logs dir").join("engine.log");
        let sink = LogSink::default();
        sink.open_file(&path).unwrap();
        for i in 0..RING_LINES + 5 {
            sink.push(&format!("line {i}"));
        }
        assert_eq!(sink.last_lines(2), ["line 503", "line 504"]);
        assert_eq!(sink.last_lines(10_000).len(), RING_LINES);
        assert_eq!(sink.last_lines(10_000)[0], "line 5");
        let text = std::fs::read_to_string(path).unwrap();
        assert_eq!(text.lines().count(), RING_LINES + 5);
    }
}
