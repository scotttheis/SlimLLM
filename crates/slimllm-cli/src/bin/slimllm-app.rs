//! Opens the desktop app with no terminal window behind it: what the SlimLLM shortcut runs.
//! It starts `slimllm gui` (the program next to it) with a hidden console, which every
//! program the app starts then shares, so none of them can pop up a window either.
//! On macOS, where this is what SlimLLM.app opens, it becomes the app instead of starting it,
//! so the Dock icon stays with the running window.

#![cfg_attr(windows, windows_subsystem = "windows")]

use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    let Ok(this) = std::env::current_exe() else {
        return ExitCode::FAILURE;
    };
    let exe = this.with_file_name(format!("slimllm{}", std::env::consts::EXE_SUFFIX));
    let mut command = Command::new(exe);
    command.arg("gui").args(std::env::args_os().skip(1));
    launch(command)
}

#[cfg(target_os = "macos")]
fn launch(mut command: Command) -> ExitCode {
    use std::os::unix::process::CommandExt;
    // Only returns when the program could not be started.
    let _ = command.exec();
    ExitCode::FAILURE
}

#[cfg(not(target_os = "macos"))]
fn launch(mut command: Command) -> ExitCode {
    slimllm_core::engine::process::hide_std(&mut command);
    match command.spawn() {
        Ok(_) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}
