//! Windows process calls for `process.rs`.

use std::ffi::c_void;

use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};

const PROCESS_TERMINATE: u32 = 0x0000_0001;
const SYNCHRONIZE: u32 = 0x0010_0000;
const WAIT_TIMEOUT: u32 = 0x0000_0102;

#[link(name = "kernel32")]
unsafe extern "system" {
    #[link_name = "OpenProcess"]
    fn open_process(access: u32, inherit: i32, process_id: u32) -> *mut c_void;
    #[link_name = "WaitForSingleObject"]
    fn wait_for_single_object(handle: *mut c_void, milliseconds: u32) -> u32;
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

/// The name the program had when the process started. The file's path now would not do:
/// an update renames a running `slimllm.exe`, and after the old copy is deleted Windows
/// reports a name from the Recycle Bin.
pub(super) fn process_name(pid: u32) -> Option<String> {
    // SAFETY: takes a flag and a process id; the handle is closed below.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.ok()?;
    let mut entry = PROCESSENTRY32W {
        dwSize: u32::try_from(size_of::<PROCESSENTRY32W>()).ok()?,
        ..Default::default()
    };
    // SAFETY: `snapshot` is a live snapshot and `entry.dwSize` is set.
    let mut more = unsafe { Process32FirstW(snapshot, &raw mut entry) }.is_ok();
    while more && entry.th32ProcessID != pid {
        // SAFETY: as above.
        more = unsafe { Process32NextW(snapshot, &raw mut entry) }.is_ok();
    }
    // SAFETY: this function owns the snapshot and has not closed it yet.
    let _ = unsafe { CloseHandle(snapshot) };
    if !more {
        return None;
    }
    let length = entry.szExeFile.iter().position(|&unit| unit == 0)?;
    let name = String::from_utf16_lossy(entry.szExeFile.get(..length)?);
    Some(super::normalize_name(&name))
}

#[cfg(test)]
mod tests {
    use std::process::{Command, Stdio};

    #[test]
    fn a_program_renamed_while_running_keeps_its_name() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("renamed-test.exe");
        let system = std::env::var("SystemRoot").unwrap();
        std::fs::copy(format!(r"{system}\System32\PING.EXE"), &exe).unwrap();
        let mut child = Command::new(&exe)
            .args(["-n", "30", "127.0.0.1"])
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        std::fs::rename(&exe, dir.path().join("something.old.exe")).unwrap();
        let name = super::process_name(child.id());
        child.kill().unwrap();
        child.wait().unwrap();
        assert_eq!(name.as_deref(), Some("renamed-test"));
    }
}
