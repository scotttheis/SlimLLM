//! Microsoft's Visual C++ runtime, which the downloaded engine needs and does not bring
//! (task 18.4). SlimLLM does not ship copies: a copy beside the engine would be used instead
//! of a newer one in Windows, and an older C++ library can crash a newer program. It says what
//! is missing and where Microsoft's installer is.

use std::path::Path;

/// The runtime files llama-server and its libraries import.
const FILES: [&str; 4] = [
    "msvcp140.dll",
    "vcruntime140.dll",
    "vcruntime140_1.dll",
    "vcomp140.dll",
];

/// Microsoft's permanent address for the current x64 installer.
pub const RUNTIME_URL: &str = "https://aka.ms/vs/17/release/vc_redist.x64.exe";

/// The runtime files Windows does not have (always empty on other systems).
#[must_use]
pub fn missing_runtime() -> Vec<String> {
    if !cfg!(windows) {
        return Vec::new();
    }
    std::env::var_os("SystemRoot")
        .map(|root| missing_in(&Path::new(&root).join("System32")))
        .unwrap_or_default()
}

pub(super) fn missing_in(folder: &Path) -> Vec<String> {
    FILES
        .iter()
        .filter(|name| !folder.join(name).is_file())
        .map(|name| (*name).to_owned())
        .collect()
}

/// What to tell a person when files are missing.
#[must_use]
pub fn runtime_help(missing: &[String]) -> Option<String> {
    (!missing.is_empty()).then(|| {
        format!(
            "Windows is missing Microsoft's Visual C++ runtime ({}), which the chat engine \
             needs. Install it from {RUNTIME_URL}",
            missing.join(", ")
        )
    })
}
