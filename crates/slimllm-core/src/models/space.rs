//! Free disk space check before a download.

use std::fmt;
use std::path::Path;

use crate::setup::size_words;

/// Extra room kept free on top of what a download needs.
const MARGIN: u64 = 1_000_000_000;

/// Not enough room on the drive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpaceError {
    /// The download plus the room kept free.
    pub needed: u64,
    pub free: u64,
    /// "E:" or the folder when the drive cannot be named.
    pub drive: String,
}

impl fmt::Display for SpaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Needs {} free on {}; {} is free.",
            size_words(self.needed),
            self.drive,
            size_words(self.free)
        )
    }
}

impl std::error::Error for SpaceError {}

/// Free bytes on the drive holding `dir` (the nearest existing parent is used).
/// `None` where this cannot be asked (other platforms, or an error).
#[must_use]
pub fn free_bytes(dir: &Path) -> Option<u64> {
    if let Some(fake) = std::env::var("SLIMLLM_TEST_FREE_BYTES")
        .ok()
        .and_then(|v| v.trim().parse().ok())
    {
        return Some(fake);
    }
    imp::free_bytes(dir)
}

/// Ok when `needed` plus a 1 GB margin fits. When free space is unknown, Ok (no check).
pub fn enough_space(dir: &Path, needed: u64) -> Result<(), SpaceError> {
    check(dir, needed, free_bytes(dir))
}

pub fn check(dir: &Path, needed: u64, free: Option<u64>) -> Result<(), SpaceError> {
    let needed = needed.saturating_add(MARGIN);
    match free {
        Some(free) if free < needed => Err(SpaceError {
            needed,
            free,
            drive: drive_name(dir),
        }),
        _ => Ok(()),
    }
}

fn drive_name(dir: &Path) -> String {
    let text = dir.to_string_lossy();
    let b = text.as_bytes();
    if b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':' {
        return text[..2].to_ascii_uppercase();
    }
    text.into_owned()
}

#[cfg(windows)]
mod imp {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::PCWSTR;

    pub fn free_bytes(dir: &Path) -> Option<u64> {
        let mut probe = dir;
        while !probe.exists() {
            probe = probe.parent()?;
        }
        let wide: Vec<u16> = probe.as_os_str().encode_wide().chain(Some(0)).collect();
        let mut free: u64 = 0;
        // SAFETY: `wide` is NUL-terminated and outlives the call; `free` is a valid out pointer.
        unsafe { GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&mut free), None, None) }
            .ok()
            .map(|()| free)
    }
}

#[cfg(not(windows))]
mod imp {
    use std::path::Path;

    pub fn free_bytes(_dir: &Path) -> Option<u64> {
        None
    }
}

#[cfg(test)]
#[path = "space_tests.rs"]
mod tests;
