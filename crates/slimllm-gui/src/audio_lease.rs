//! The GUI's core lease check, with a direct identity check for this process.

use slimllm_core::engine::lease::{self, Lease};
use slimllm_core::engine::process;
use slimllm_core::paths::AppPaths;

/// Checks leases through core while avoiding a Windows `tasklist` query for our own PID.
pub(crate) fn read(paths: &AppPaths) -> Option<Lease> {
    let pid = std::process::id();
    let executable = std::env::current_exe()
        .ok()
        .and_then(|path| process::program_name(&path));
    lease::read_lease_with(paths, &|owner, expected| {
        if owner != pid {
            return process::is_running_as(owner, expected);
        }
        match (expected, executable.as_deref()) {
            (None, _) => true,
            (Some(expected), Some(actual)) => names_match(actual, expected),
            (Some(_), None) => process::is_running_as(owner, expected),
        }
    })
}

fn names_match(actual: &str, expected: &str) -> bool {
    actual == expected
        || (actual.len() == 15 && expected.starts_with(actual))
        || (expected.len() == 15 && actual.starts_with(expected))
}

#[cfg(test)]
#[path = "audio_lease_tests.rs"]
mod tests;
