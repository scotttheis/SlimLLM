//! Small OS-specific process helpers: hidden launch, liveness check and termination.
//!
//! Rust's standard library cannot signal or inspect another process by PID, and no approved
//! crate does it, so these use the operating system's own process APIs and tools (`kill` on
//! Unix; process handles and `taskkill` on Windows). See the project plan Section 8, 2026-11-09.

use std::process::{Command as StdCommand, Stdio};

/// Windows `CREATE_NO_WINDOW`: the child gets no console window.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Makes a command start without a console window (Windows) or in its own process group
/// (Unix), so a terminal Ctrl-C does not reach it and the group can be signalled together.
pub fn hide(command: &mut tokio::process::Command) {
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    #[cfg(unix)]
    command.process_group(0);
}

/// Same as [`hide`] for a `std::process::Command`.
pub fn hide_std(command: &mut StdCommand) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
}

/// Stops child processes from inheriting this process's own stdin/stdout/stderr handles.
///
/// Windows `CreateProcess` passes every inheritable handle to the child. Without this, a
/// long-lived background child keeps the caller's output pipe open, so anything reading
/// `slimllm start`'s output (a script, a test, `| more`) waits until the server exits.
/// Handles given to a child explicitly (`Stdio::from(file)`) are still passed. No-op on Unix,
/// where the standard library already marks descriptors close-on-exec.
pub fn stop_inheriting_std_handles() {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        const HANDLE_FLAG_INHERIT: u32 = 1;
        // kernel32 is always linked on Windows; declared here because no approved crate
        // wraps it (the project plan Section 8, 2026-11-09).
        unsafe extern "system" {
            fn SetHandleInformation(handle: *mut std::ffi::c_void, mask: u32, flags: u32) -> i32;
        }
        for handle in [
            std::io::stdin().as_raw_handle(),
            std::io::stdout().as_raw_handle(),
            std::io::stderr().as_raw_handle(),
        ] {
            if !handle.is_null() {
                // SAFETY: the handle belongs to this process (or is invalid, in which case
                // the call fails harmlessly); only its inherit flag is changed.
                unsafe {
                    SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0);
                }
            }
        }
    }
}

pub(crate) fn run_quiet(program: &str, args: &[&str]) -> Option<std::process::Output> {
    let mut command = StdCommand::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command.output().ok()
}

#[cfg(windows)]
mod windows_process {
    use std::ffi::c_void;

    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x0000_1000;
    const PROCESS_TERMINATE: u32 = 0x0000_0001;
    const SYNCHRONIZE: u32 = 0x0010_0000;
    const WAIT_TIMEOUT: u32 = 0x0000_0102;
    const IMAGE_PATH_CAPACITY: usize = 32_768;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        #[link_name = "OpenProcess"]
        fn open_process(access: u32, inherit: i32, process_id: u32) -> *mut c_void;
        #[link_name = "WaitForSingleObject"]
        fn wait_for_single_object(handle: *mut c_void, milliseconds: u32) -> u32;
        #[link_name = "QueryFullProcessImageNameW"]
        fn query_full_process_image_name(
            handle: *mut c_void,
            flags: u32,
            image_path: *mut u16,
            size: *mut u32,
        ) -> i32;
        #[link_name = "CloseHandle"]
        fn close_handle(handle: *mut c_void) -> i32;
        #[link_name = "TerminateProcess"]
        fn terminate_process(handle: *mut c_void, exit_code: u32) -> i32;
    }

    pub(super) fn is_alive(pid: u32) -> bool {
        // SAFETY: OpenProcess takes integer arguments and returns a handle or null.
        let handle = unsafe { open_process(SYNCHRONIZE, 0, pid) };
        if handle.is_null() {
            return false;
        }

        // SAFETY: The non-null process handle was opened with SYNCHRONIZE access.
        let result = unsafe { wait_for_single_object(handle, 0) };
        // SAFETY: This function owns the handle and has not closed it yet.
        let _ = unsafe { close_handle(handle) };
        result == WAIT_TIMEOUT
    }

    pub(super) fn terminate(pid: u32) -> bool {
        // SAFETY: OpenProcess takes integer arguments and returns a handle or null.
        let handle = unsafe { open_process(PROCESS_TERMINATE, 0, pid) };
        if handle.is_null() {
            return false;
        }

        // SAFETY: `handle` was opened with PROCESS_TERMINATE access.
        let terminated = unsafe { terminate_process(handle, 1) } != 0;
        // SAFETY: This function owns the handle and has not closed it yet.
        let _ = unsafe { close_handle(handle) };
        terminated
    }

    pub(super) fn process_name(pid: u32) -> Option<String> {
        // SAFETY: OpenProcess takes integer arguments and returns a handle or null.
        let handle = unsafe { open_process(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return None;
        }

        let mut image_path = vec![0_u16; IMAGE_PATH_CAPACITY];
        let mut size = image_path.len() as u32;
        // SAFETY: image_path is writable for `size` UTF-16 characters, and the handle has
        // PROCESS_QUERY_LIMITED_INFORMATION access as required by this function.
        let succeeded =
            unsafe { query_full_process_image_name(handle, 0, image_path.as_mut_ptr(), &mut size) }
                != 0;
        // SAFETY: This function owns the handle and has not closed it yet.
        let _ = unsafe { close_handle(handle) };
        if !succeeded {
            return None;
        }

        let length = usize::try_from(size).ok()?;
        let image_path = String::from_utf16_lossy(image_path.get(..length)?);
        std::path::Path::new(&image_path)
            .file_name()
            .map(|name| super::normalize_name(&name.to_string_lossy()))
    }
}

/// True if a process with this PID exists.
#[must_use]
pub fn is_alive(pid: u32) -> bool {
    // Not a real PID: on Linux `kill -0 4294967295` wraps to pid_t -1
    // ("signal every process") and succeeds, and pid 0 means this group.
    if pid == 0 || pid > i32::MAX as u32 {
        return false;
    }
    #[cfg(windows)]
    {
        windows_process::is_alive(pid)
    }
    #[cfg(target_os = "macos")]
    {
        process_name(pid).is_some()
    }
    #[cfg(target_os = "linux")]
    {
        // Not `kill -0`: it succeeds for a finished process its parent has not collected yet,
        // and reads a number too large for a PID as "every process".
        std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .is_ok_and(|stat| stat_is_running(&stat))
    }
    #[cfg(all(unix, not(any(target_os = "macos", target_os = "linux"))))]
    {
        real_pid(pid)
            && run_quiet("kill", &["-0", &pid.to_string()]).is_some_and(|out| out.status.success())
    }
}

/// Whether `/proc/<pid>/stat` describes a running process. The state letter follows the program
/// name, which is in brackets and may itself hold brackets; `Z` and `X` have finished.
#[cfg(any(target_os = "linux", test))]
fn stat_is_running(stat: &str) -> bool {
    stat.rsplit_once(')').is_some_and(|(_, rest)| {
        !matches!(rest.trim_start().chars().next(), None | Some('Z' | 'X'))
    })
}

/// Whether `pid` can name one Unix process. `kill` reads 0 and numbers past `i32::MAX` as
/// groups of processes, so neither may ever reach it.
#[cfg(any(unix, test))]
fn real_pid(pid: u32) -> bool {
    i32::try_from(pid).is_ok_and(|pid| pid > 0)
}

/// Asks the process group led by `pid` to exit (Unix SIGTERM). Windows has no graceful
/// signal for a process without a console, so this returns `false` there and callers
/// force-kill; llama-server's router children exit on their own when the router dies.
#[must_use]
pub fn request_exit(pid: u32) -> bool {
    #[cfg(windows)]
    {
        let _ = pid;
        false
    }
    #[cfg(unix)]
    {
        real_pid(pid)
            && run_quiet("kill", &["-TERM", &format!("-{pid}")])
                .is_some_and(|out| out.status.success())
    }
}

/// Force-kills `pid` and everything it started (Windows `taskkill /T /F`, with a direct
/// process-handle fallback for `pid`; Unix SIGKILL to the process group led by `pid`, then to
/// `pid` itself). Returns the PIDs that were told to die, `pid` included, so callers can wait
/// until they are really gone: a killed model process can take a moment to release GPU memory
/// and exit.
#[must_use]
pub fn force_kill_tree(pid: u32) -> Vec<u32> {
    let mut pids = vec![pid];
    #[cfg(windows)]
    {
        let taskkill_succeeded =
            if let Some(out) = run_quiet("taskkill", &["/PID", &pid.to_string(), "/T", "/F"]) {
                pids.extend(killed_pids(&String::from_utf8_lossy(&out.stdout)));
                out.status.success()
            } else {
                false
            };
        if !taskkill_succeeded {
            let _ = windows_process::terminate(pid);
        }
    }
    #[cfg(unix)]
    if real_pid(pid) {
        let _ = run_quiet("kill", &["-KILL", &format!("-{pid}")]);
        let _ = run_quiet("kill", &["-KILL", &pid.to_string()]);
    }
    pids.sort_unstable();
    pids.dedup();
    pids
}

/// PIDs from `taskkill` output: one line per terminated process, whose first number is that
/// process's PID ("SUCCESS: The process with PID 36644 (child process of PID 15644) ...").
/// Taking the first number keeps this working with translated Windows messages.
#[must_use]
pub fn killed_pids(taskkill_output: &str) -> Vec<u32> {
    taskkill_output
        .lines()
        .filter_map(|line| {
            line.split(|c: char| !c.is_ascii_digit())
                .find(|part| !part.is_empty())
                .and_then(|digits| digits.parse().ok())
        })
        .collect()
}

/// Waits until none of `pids` exists, up to `limit`. Returns `false` on timeout.
pub async fn wait_gone(pids: &[u32], limit: std::time::Duration) -> bool {
    let started = std::time::Instant::now();
    loop {
        let pids = pids.to_vec();
        let any_alive = tokio::task::spawn_blocking(move || pids.into_iter().any(is_alive))
            .await
            .unwrap_or(true);
        if !any_alive {
            return true;
        }
        if started.elapsed() > limit {
            return false;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

/// The program name of process `pid`, lower-case and without `.exe`; `None` if the process
/// does not exist or this OS gives no cheap way to ask (then callers cannot tell).
#[must_use]
pub fn process_name(pid: u32) -> Option<String> {
    #[cfg(windows)]
    {
        windows_process::process_name(pid)
    }
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string(format!("/proc/{pid}/comm"))
            .ok()
            .map(|name| normalize_name(name.trim()))
    }
    #[cfg(target_os = "macos")]
    {
        let out = run_quiet(
            "/bin/ps",
            &["-ww", "-p", &pid.to_string(), "-o", "stat=", "-o", "comm="],
        )?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let (state, command) = text.trim().split_once(char::is_whitespace)?;
        // A zombie still has a PID until its parent reaps it, but it has already exited.
        if state.starts_with('Z') {
            return None;
        }
        program_name(std::path::Path::new(command.trim_start()))
    }
    #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
    {
        let _ = pid;
        None
    }
}

/// The name [`process_name`] reports for a process started from `program`.
#[must_use]
pub fn program_name(program: &std::path::Path) -> Option<String> {
    program
        .file_name()
        .map(|name| normalize_name(&name.to_string_lossy()))
}

fn normalize_name(name: &str) -> String {
    let lower = name.to_lowercase();
    lower
        .strip_suffix(".exe")
        .map_or(lower.clone(), str::to_owned)
}

/// True if `pid` exists and, when `expected` is given, runs that program. Guards against a
/// stale PID file whose PID the OS has since given to an unrelated program, which must never
/// be stopped. On macOS, the process must appear in the system process list with a name.
#[must_use]
pub fn is_running_as(pid: u32, expected: Option<&str>) -> bool {
    #[cfg(target_os = "macos")]
    {
        process_name(pid)
            .is_some_and(|actual| expected.is_none_or(|expected| names_match(&actual, expected)))
    }
    #[cfg(not(target_os = "macos"))]
    {
        if !is_alive(pid) {
            return false;
        }
        match (expected, process_name(pid)) {
            (Some(expected), Some(actual)) => names_match(&actual, expected),
            _ => true,
        }
    }
}

/// Linux truncates `/proc/<pid>/comm` to 15 bytes, so a 15-byte name matches by prefix.
fn names_match(actual: &str, expected: &str) -> bool {
    actual == expected
        || (!cfg!(target_os = "macos") && actual.len() == 15 && expected.starts_with(actual))
}

#[cfg(test)]
mod tests {
    use super::{is_alive, is_running_as, killed_pids, names_match, process_name, program_name};

    #[test]
    fn taskkill_output_is_parsed() {
        let out = "SUCCESS: The process with PID 36644 (child process of PID 15644) has been terminated.\r\n\
                   SUCCESS: The process with PID 15644 (child process of PID 26896) has been terminated.\r\n";
        assert_eq!(killed_pids(out), [36644, 15644]);
        assert!(killed_pids("ERROR: no such process\n").is_empty());
    }

    #[test]
    fn names_compare_like_the_os_reports_them() {
        assert!(names_match("llama-server", "llama-server"));
        // Linux /proc/<pid>/comm keeps only 15 bytes.
        assert_eq!(
            names_match("slimllm-test-ab", "slimllm-test-abcdef"),
            !cfg!(target_os = "macos")
        );
        assert!(!names_match("notepad", "llama-server"));
        assert_eq!(
            program_name(std::path::Path::new("dir with space/Llama-Server.EXE")).as_deref(),
            Some("llama-server")
        );
    }

    #[test]
    fn finished_processes_and_impossible_pids_are_not_running() {
        assert!(super::stat_is_running("12 (a) b) S 1 12"));
        assert!(!super::stat_is_running("12 (llama-server) Z 1 12"));
        assert!(super::real_pid(1));
        assert!(!super::real_pid(0));
        assert!(!super::real_pid(u32::MAX));
    }

    #[test]
    fn own_process_is_recognised_and_a_wrong_name_is_not() {
        let me = std::process::id();
        let exe = std::env::current_exe().unwrap();
        let name = program_name(&exe).unwrap();
        assert!(is_alive(me));
        assert!(!is_alive(u32::MAX));
        assert!(is_running_as(me, Some(&name)));
        assert!(is_running_as(me, None));
        if cfg!(any(windows, target_os = "linux", target_os = "macos")) {
            assert!(process_name(me).is_some_and(|actual| names_match(&actual, &name)));
            assert!(!is_running_as(me, Some("surely-not-this-program")));
        }
    }
}
