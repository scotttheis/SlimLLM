//! Locate the fixture binaries Cargo builds for workspace tests.

use std::path::PathBuf;
use std::process::Command;

/// The stdio MCP test server.
pub fn mock_mcp() -> PathBuf {
    binary_path("mock-mcp")
}

/// Return a test binary's path, building it for a standalone test run if needed.
pub fn binary_path(name: &str) -> PathBuf {
    let exe = std::env::current_exe().expect("current test executable");
    let filename = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    // Cargo places test binaries in either deps/ or build/<crate>/<hash>/out/.
    let mut candidates = exe
        .ancestors()
        .skip(1)
        .take(5)
        .map(|dir| dir.join(&filename));
    if let Some(existing) = candidates.find(|path| path.is_file()) {
        return existing;
    }

    let output = Command::new(env!("CARGO"))
        .args([
            "build",
            "-p",
            "mock-engine",
            "--bin",
            name,
            "--message-format=json",
        ])
        .output()
        .expect("run cargo to build the mock server");
    assert!(
        output.status.success(),
        "building {name} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .filter(|message| message["target"]["name"] == name)
        .find_map(|message| message["executable"].as_str().map(PathBuf::from))
        .unwrap_or_else(|| panic!("Cargo did not report a path for {name}"))
}
