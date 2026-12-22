use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use slimllm_core::engine::process::hide_std;
use slimllm_core::gpu_memory::GpuMemory;

use super::{Memory, parse_smi};

const SMI_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) fn read() -> Option<Memory> {
    let text = run_smi()?;
    let (vram_total_mib, vram_free_mib) = parse_smi(&text)?;
    Some(Memory {
        vram_total_mib,
        vram_free_mib,
        ram_free_mib: ram_free_mib()?,
    })
}

pub(super) fn process_vram_mib(pid: u32) -> u32 {
    GpuMemory::read().map_or(0, |gpu| gpu.tree_mb(pid))
}

fn run_smi() -> Option<String> {
    let mut command = Command::new("nvidia-smi");
    command
        .args([
            "--query-gpu=memory.total,memory.free",
            "--format=csv,noheader,nounits",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    hide_std(&mut command);
    let mut child = command.spawn().ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) | Err(_) => return None,
            Ok(None) if start.elapsed() > SMI_TIMEOUT => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    let mut text = String::new();
    child.stdout.take()?.read_to_string(&mut text).ok()?;
    Some(text)
}

#[cfg(windows)]
fn ram_free_mib() -> Option<u32> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut status = MEMORYSTATUSEX {
        dwLength: u32::try_from(std::mem::size_of::<MEMORYSTATUSEX>()).ok()?,
        ..Default::default()
    };
    // SAFETY: `status` is a valid, writable MEMORYSTATUSEX with `dwLength` set, as the call
    // requires; it is only read after the call succeeds.
    unsafe { GlobalMemoryStatusEx(&mut status).ok()? };
    u32::try_from(status.ullAvailPhys / (1024 * 1024)).ok()
}

#[cfg(not(windows))]
fn ram_free_mib() -> Option<u32> {
    super::parse_meminfo(&std::fs::read_to_string("/proc/meminfo").ok()?)
}
