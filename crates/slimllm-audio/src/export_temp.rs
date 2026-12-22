use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static PARTIAL_ID: AtomicU64 = AtomicU64::new(0);

pub(super) struct PartialOutput {
    path: PathBuf,
    committed: bool,
}

impl PartialOutput {
    pub(super) fn create(output: &Path) -> io::Result<Self> {
        let parent = match output.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent,
            _ => Path::new("."),
        };
        let Some(name) = output.file_name() else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "output path must name a file",
            ));
        };
        for _ in 0..1_000 {
            let id = PARTIAL_ID.fetch_add(1, Ordering::Relaxed);
            let path = sibling_name(parent, name, "partial", id);
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(file) => {
                    drop(file);
                    return Ok(Self {
                        path,
                        committed: false,
                    });
                }
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "could not reserve a unique partial output file",
        ))
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn commit(&mut self, output: &Path) -> io::Result<()> {
        #[cfg(windows)]
        replace_on_windows(&self.path, output)?;
        #[cfg(not(windows))]
        fs::rename(&self.path, output)?;
        self.committed = true;
        Ok(())
    }
}

impl Drop for PartialOutput {
    fn drop(&mut self) {
        if !self.committed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[cfg(windows)]
fn replace_on_windows(partial: &Path, output: &Path) -> io::Result<()> {
    match fs::metadata(output) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => fs::rename(partial, output),
        Err(error) => Err(error),
        Ok(metadata) if !metadata.is_file() => Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "the output path is not a regular file",
        )),
        Ok(_) => {
            let parent = match output.parent() {
                Some(parent) if !parent.as_os_str().is_empty() => parent,
                _ => Path::new("."),
            };
            let Some(name) = output.file_name() else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "output path must name a file",
                ));
            };
            let backup = unique_backup(parent, name)?;
            fs::rename(output, &backup)?;
            match fs::rename(partial, output) {
                Ok(()) => {
                    let _ = fs::remove_file(backup);
                    Ok(())
                }
                Err(error) => match fs::rename(&backup, output) {
                    Ok(()) => Err(error),
                    Err(restore_error) => Err(io::Error::new(
                        error.kind(),
                        format!(
                            "{error}; could not restore the previous output from '{}': {restore_error}",
                            backup.display()
                        ),
                    )),
                },
            }
        }
    }
}

#[cfg(windows)]
fn unique_backup(parent: &Path, name: &std::ffi::OsStr) -> io::Result<PathBuf> {
    for _ in 0..1_000 {
        let id = PARTIAL_ID.fetch_add(1, Ordering::Relaxed);
        let path = sibling_name(parent, name, "previous", id);
        if !path.exists() {
            return Ok(path);
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "could not reserve a backup path for the previous output",
    ))
}

fn sibling_name(parent: &Path, name: &std::ffi::OsStr, suffix: &str, id: u64) -> PathBuf {
    let mut filename = OsString::from(".");
    filename.push(name);
    filename.push(format!(
        ".slimllm-export-{}-{id}.{suffix}",
        std::process::id()
    ));
    parent.join(filename)
}
