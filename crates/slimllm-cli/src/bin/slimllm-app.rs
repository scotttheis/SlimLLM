//! Opens the desktop app with no terminal window behind it: what the SlimLLM shortcut runs.
//! It starts `slimllm gui` (the program next to it) with a hidden console, which every
//! program the app starts then shares, so none of them can pop up a window either.

#![cfg_attr(windows, windows_subsystem = "windows")]

use std::process::{Command, ExitCode};

fn main() -> ExitCode {
    let Ok(this) = std::env::current_exe() else {
        return ExitCode::FAILURE;
    };
    let exe = this.with_file_name(format!("slimllm{}", std::env::consts::EXE_SUFFIX));
    let mut command = Command::new(exe);
    command.arg("gui").args(std::env::args_os().skip(1));
    slimllm_core::engine::process::hide_std(&mut command);
    match command.spawn() {
        Ok(_) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}
