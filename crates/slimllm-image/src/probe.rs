//! Reading free memory: the trait, the real probe and the pure text parsers.

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
mod nvidia;

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
mod macos;

use crate::error::ImageError;
use crate::plan::Memory;

pub trait MemoryProbe: Send + Sync {
    fn read(&self) -> Option<Memory>;
    fn process_vram_mib(&self, pid: u32) -> u32;

    fn uses_unified_memory(&self) -> bool {
        false
    }
}

pub(crate) fn memory_unavailable() -> ImageError {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        ImageError::Engine("could not read the Mac's available Metal memory".into())
    } else {
        ImageError::NeedsCuda("the NVIDIA driver".into())
    }
}

/// The probe used by the real app for its graphics backend.
#[derive(Clone, Copy, Debug, Default)]
pub struct RealProbe;

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
use macos as platform;
#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
use nvidia as platform;

impl MemoryProbe for RealProbe {
    fn read(&self) -> Option<Memory> {
        platform::read()
    }

    fn process_vram_mib(&self, pid: u32) -> u32 {
        platform::process_vram_mib(pid)
    }

    fn uses_unified_memory(&self) -> bool {
        cfg!(all(target_os = "macos", target_arch = "aarch64"))
    }
}

/// Parses the first line of `memory.total, memory.free` (MiB) into `(total, free)`.
#[must_use]
pub fn parse_smi(text: &str) -> Option<(u32, u32)> {
    let line = text.lines().next()?;
    let mut parts = line.split(',');
    let total = parts.next()?.trim().parse().ok()?;
    let free = parts.next()?.trim().parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((total, free))
}

/// Finds `MemAvailable:  1234 kB` in `/proc/meminfo` text and returns MiB.
#[must_use]
pub fn parse_meminfo(text: &str) -> Option<u32> {
    let rest = text
        .lines()
        .find_map(|line| line.strip_prefix("MemAvailable:"))?;
    let kb: u64 = rest.trim().strip_suffix("kB")?.trim().parse().ok()?;
    u32::try_from(kb / 1024).ok()
}

#[cfg(test)]
#[path = "probe_tests.rs"]
mod tests;
