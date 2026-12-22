//! The error log: one file, `<logs>/errors.log`, that collects every problem from every
//! SlimLLM command, so a later session (or `slimllm errors`, or the `recent_errors` MCP tool)
//! can look in one place. It holds:
//! - error-level log lines (the CLI adds a tracing layer that writes them here),
//! - crashes (Rust panics) with the thread, source location and a backtrace,
//! - commands that ended with an error,
//! - desktop or terminal app runs that ended without a clean exit (a hard crash, a forced
//!   close or a shutdown), found on the next start.
//!
//! Writing never fails loudly: a broken log must not break the app.

use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

/// File name of the error log inside the logs folder.
pub const FILE_NAME: &str = "errors.log";
/// The previous error log, kept once when the current one grows past [`MAX_BYTES`].
pub const OLD_FILE_NAME: &str = "errors.old.log";
/// Size at which the error log is moved aside on the next start.
pub const MAX_BYTES: u64 = 2 * 1024 * 1024;
const MARKER_PREFIX: &str = "running-";
const MARKER_SUFFIX: &str = ".txt";

/// Handle to the error log file. Cheap to clone.
#[derive(Clone, Debug)]
pub struct ErrorLog {
    path: PathBuf,
}

impl ErrorLog {
    /// Opens the error log in `logs_dir`, creating the folder, and moves a log that grew past
    /// [`MAX_BYTES`] to [`OLD_FILE_NAME`] (replacing an older one).
    #[must_use]
    pub fn open(logs_dir: &Path) -> Self {
        let _ = std::fs::create_dir_all(logs_dir);
        let path = logs_dir.join(FILE_NAME);
        if std::fs::metadata(&path).is_ok_and(|meta| meta.len() > MAX_BYTES) {
            let _ = std::fs::rename(&path, logs_dir.join(OLD_FILE_NAME));
        }
        Self { path }
    }

    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Appends one entry: a header line with the time (UTC), kind and process id, then `text`.
    pub fn append(&self, kind: &str, text: &str) {
        let entry = format!(
            "=== {} [{kind}] pid {} ===\n{}\n",
            now_utc(),
            std::process::id(),
            text.trim_end()
        );
        if let Ok(mut file) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
        {
            let _ = file.write_all(entry.as_bytes());
        }
    }

    /// Records every panic (on any thread) here, with a backtrace, then runs the previous hook
    /// so the message still reaches stderr.
    pub fn install_panic_hook(&self) {
        let log = self.clone();
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let thread = std::thread::current();
            let name = thread.name().unwrap_or("unnamed");
            let location = info
                .location()
                .map_or_else(|| "unknown place".to_string(), ToString::to_string);
            let message = panic_message(info.payload());
            let backtrace = std::backtrace::Backtrace::force_capture();
            log.append(
                "crash",
                &format!(
                    "thread '{name}' panicked at {location}:\n{message}\n\nbacktrace:\n{backtrace}"
                ),
            );
            previous(info);
        }));
    }

    /// Marks a long-running app (`gui`, `tui`) as running until the returned guard drops.
    /// First it reports earlier runs whose marker is still there although their process is gone:
    /// those ended without a clean exit. `is_alive` checks a process id.
    #[must_use]
    pub fn start_run(&self, command: &str, is_alive: &dyn Fn(u32) -> bool) -> RunGuard {
        let dir = self
            .path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        let own = std::process::id();
        for (pid, marker) in markers(&dir) {
            if pid == own || is_alive(pid) {
                continue;
            }
            let started = std::fs::read_to_string(&marker).unwrap_or_default();
            self.append(
                "unclean-exit",
                &format!(
                    "an earlier run (pid {pid}) ended without a clean exit: a hard crash (for \
                     example inside a graphics or GPU driver, which leaves no panic), a forced \
                     close, or the PC shutting down.\n{}",
                    started.trim()
                ),
            );
            let _ = std::fs::remove_file(&marker);
        }
        let marker = dir.join(format!("{MARKER_PREFIX}{own}{MARKER_SUFFIX}"));
        let _ = std::fs::write(
            &marker,
            format!("command: slimllm {command}\nstarted: {}\n", now_utc()),
        );
        RunGuard { marker }
    }

    /// The last `max_lines` lines of the error log (empty when there is none yet).
    #[must_use]
    pub fn recent(&self, max_lines: usize) -> String {
        let text = std::fs::read(&self.path).unwrap_or_default();
        let text = String::from_utf8_lossy(&text);
        let lines: Vec<&str> = text.lines().collect();
        let start = lines.len().saturating_sub(max_lines);
        lines[start..].join("\n")
    }
}

/// Removes the running marker when the app exits normally (or unwinds from a panic, which the
/// panic hook already recorded).
#[derive(Debug)]
pub struct RunGuard {
    marker: PathBuf,
}

impl Drop for RunGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.marker);
    }
}

fn markers(dir: &Path) -> Vec<(u32, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(std::result::Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let pid = name
                .strip_prefix(MARKER_PREFIX)?
                .strip_suffix(MARKER_SUFFIX)?
                .parse()
                .ok()?;
            Some((pid, entry.path()))
        })
        .collect()
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        (*text).to_string()
    } else if let Some(text) = payload.downcast_ref::<String>() {
        text.clone()
    } else {
        "(no message)".to_string()
    }
}

fn now_utc() -> String {
    OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .unwrap_or_else(|_| "unknown time".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn append_and_recent_round_trip() {
        let tmp = tempfile::tempdir().unwrap();
        let log = ErrorLog::open(&tmp.path().join("logs"));
        assert_eq!(log.recent(10), "");
        log.append("command-failed", "slimllm start: boom\n");
        log.append("error", "second");
        let all = log.recent(100);
        assert!(all.contains("[command-failed] pid"), "{all}");
        assert!(all.contains("slimllm start: boom"));
        assert_eq!(log.recent(1), "second");
    }

    #[test]
    fn big_log_is_moved_aside_on_open() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(FILE_NAME);
        std::fs::write(&path, vec![b'x'; usize::try_from(MAX_BYTES).unwrap() + 1]).unwrap();
        let log = ErrorLog::open(tmp.path());
        assert!(!log.path().exists());
        assert!(tmp.path().join(OLD_FILE_NAME).exists());
    }

    #[test]
    fn stale_marker_is_reported_once_and_own_marker_is_removed_on_drop() {
        let tmp = tempfile::tempdir().unwrap();
        let log = ErrorLog::open(tmp.path());
        let stale = tmp.path().join("running-4000000001.txt");
        std::fs::write(&stale, "command: slimllm gui\nstarted: earlier\n").unwrap();
        let alive = tmp.path().join("running-4000000002.txt");
        std::fs::write(&alive, "command: slimllm tui\n").unwrap();

        let guard = log.start_run("gui", &|pid| pid == 4_000_000_002);
        let text = log.recent(100);
        assert!(text.contains("[unclean-exit]"), "{text}");
        assert!(text.contains("pid 4000000001") && text.contains("command: slimllm gui"));
        assert!(!text.contains("4000000002"), "a live run is not reported");
        assert!(!stale.exists() && alive.exists());

        let own = tmp
            .path()
            .join(format!("running-{}.txt", std::process::id()));
        assert!(own.exists());
        drop(guard);
        assert!(!own.exists());

        let _again = log.start_run("gui", &|_| true);
        assert_eq!(log.recent(100).matches("[unclean-exit]").count(), 1);
    }

    // nextest runs each test in its own process, so the global hook stays inside this test.
    #[test]
    fn a_panic_on_another_thread_is_recorded_with_its_location() {
        let tmp = tempfile::tempdir().unwrap();
        let log = ErrorLog::open(tmp.path());
        log.install_panic_hook();
        let joined = std::thread::Builder::new()
            .name("worker-x".into())
            .spawn(|| panic!("boom in worker"))
            .unwrap()
            .join();
        assert!(joined.is_err());
        let _ = std::panic::take_hook();
        let text = log.recent(1000);
        assert!(text.contains("[crash]"), "{text}");
        assert!(text.contains("thread 'worker-x' panicked at"), "{text}");
        assert!(text.contains("errlog.rs") && text.contains("boom in worker"));
        assert!(text.contains("backtrace:"));
    }

    #[test]
    fn panic_payloads_become_text() {
        assert_eq!(panic_message(&"plain"), "plain");
        assert_eq!(panic_message(&String::from("owned")), "owned");
        assert_eq!(panic_message(&5_u8), "(no message)");
    }
}
