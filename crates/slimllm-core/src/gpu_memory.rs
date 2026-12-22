//! How much GPU memory (VRAM) each process on this PC holds, and which process started which,
//! so the app can say how much its Chat engine (llama-server and the model processes it
//! starts) and its own Audio models use.
//!
//! Windows: the "GPU Process Memory" performance counters (dedicated usage per process), the
//! same numbers Task Manager shows. `nvidia-smi` cannot help there: under the normal Windows
//! driver it reports "N/A" for every process. Elsewhere: `nvidia-smi --query-compute-apps`
//! and `/proc` for the parent links.

use std::collections::{HashMap, HashSet};

/// One reading of every process's GPU memory and the process family tree.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GpuMemory {
    /// Dedicated GPU memory per process, in bytes.
    bytes: HashMap<u32, u64>,
    /// Process -> its parent.
    parents: HashMap<u32, u32>,
    /// Process -> program name, lower-case, without `.exe`.
    names: HashMap<u32, String>,
}

const MIB: u64 = 1024 * 1024;

impl GpuMemory {
    /// Builds a reading from parts (used by tests and the readers below).
    #[must_use]
    pub fn from_parts(
        bytes: HashMap<u32, u64>,
        processes: impl IntoIterator<Item = (u32, u32, String)>,
    ) -> Self {
        let mut parents = HashMap::new();
        let mut names = HashMap::new();
        for (pid, parent, name) in processes {
            parents.insert(pid, parent);
            names.insert(pid, normalize_name(&name));
        }
        Self {
            bytes,
            parents,
            names,
        }
    }

    /// Reads the numbers now. Blocking (a few tens of milliseconds); `None` when this PC
    /// cannot tell (no counters, no NVIDIA tools).
    #[must_use]
    pub fn read() -> Option<Self> {
        platform::read()
    }

    /// The program name of `pid` as seen in this reading.
    #[must_use]
    pub fn name(&self, pid: u32) -> Option<&str> {
        self.names.get(&pid).map(String::as_str)
    }

    /// GPU memory `pid` itself holds, in MiB.
    #[must_use]
    pub fn process_mb(&self, pid: u32) -> u32 {
        to_mb(self.bytes.get(&pid).copied().unwrap_or(0))
    }

    /// GPU memory held by `root` and every process it started (and they started), in MiB.
    #[must_use]
    pub fn tree_mb(&self, root: u32) -> u32 {
        let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
        for (&pid, &parent) in &self.parents {
            if pid != parent {
                children.entry(parent).or_default().push(pid);
            }
        }
        let mut seen = HashSet::new();
        let mut todo = vec![root];
        let mut total = 0;
        while let Some(pid) = todo.pop() {
            if !seen.insert(pid) {
                continue;
            }
            total += self.bytes.get(&pid).copied().unwrap_or(0);
            if let Some(kids) = children.get(&pid) {
                todo.extend(kids);
            }
        }
        to_mb(total)
    }
}

fn to_mb(bytes: u64) -> u32 {
    u32::try_from((bytes + MIB / 2) / MIB).unwrap_or(u32::MAX)
}

fn normalize_name(name: &str) -> String {
    let lower = name.trim().to_ascii_lowercase();
    lower.strip_suffix(".exe").unwrap_or(&lower).to_owned()
}

/// The process id in a "GPU Process Memory" counter instance name, such as
/// `pid_41400_luid_0x00000000_0x0001225c_phys_0`.
#[must_use]
pub fn instance_pid(instance: &str) -> Option<u32> {
    instance
        .strip_prefix("pid_")?
        .split('_')
        .next()?
        .parse()
        .ok()
}

/// "Chat 5.2 GB" style size for a number of MiB.
#[must_use]
pub fn size_text(mb: u32) -> String {
    if mb >= 1024 {
        format!("{:.1} GB", f64::from(mb) / 1024.0)
    } else {
        format!("{mb} MB")
    }
}

#[cfg(windows)]
mod platform {
    use std::collections::HashMap;

    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Performance::{
        PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_LARGE, PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA,
        PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData, PdhGetFormattedCounterArrayW,
        PdhOpenQueryW,
    };
    use windows::core::{PCWSTR, w};

    use super::{GpuMemory, instance_pid};

    pub(super) fn read() -> Option<GpuMemory> {
        let bytes = dedicated_bytes()?;
        Some(GpuMemory::from_parts(bytes, processes()))
    }

    /// Dedicated GPU memory per process, summed over its adapters.
    fn dedicated_bytes() -> Option<HashMap<u32, u64>> {
        let mut query = PDH_HQUERY::default();
        // SAFETY: plain PDH calls on a query this function opens and always closes; the
        // item buffer is sized by PDH's own first call and read only up to `count` items.
        unsafe {
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
                return None;
            }
            let result = (|| {
                let mut counter = PDH_HCOUNTER::default();
                let path = w!("\\GPU Process Memory(*)\\Dedicated Usage");
                if PdhAddEnglishCounterW(query, path, 0, &mut counter) != 0 {
                    return None;
                }
                if PdhCollectQueryData(query) != 0 {
                    return None;
                }
                let (mut size, mut count) = (0u32, 0u32);
                let status = PdhGetFormattedCounterArrayW(
                    counter,
                    PDH_FMT_LARGE,
                    &mut size,
                    &mut count,
                    None,
                );
                if status != PDH_MORE_DATA || size == 0 {
                    return Some(HashMap::new());
                }
                // u64 words keep the buffer aligned for the items PDH writes into it.
                let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
                let items = buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
                if PdhGetFormattedCounterArrayW(
                    counter,
                    PDH_FMT_LARGE,
                    &mut size,
                    &mut count,
                    Some(items),
                ) != 0
                {
                    return None;
                }
                let mut out: HashMap<u32, u64> = HashMap::new();
                for item in std::slice::from_raw_parts(items, count as usize) {
                    if item.FmtValue.CStatus != 0 {
                        continue;
                    }
                    let Ok(name) = item.szName.to_string() else {
                        continue;
                    };
                    let Some(pid) = instance_pid(&name) else {
                        continue;
                    };
                    let value = u64::try_from(item.FmtValue.Anonymous.largeValue).unwrap_or(0);
                    *out.entry(pid).or_default() += value;
                }
                Some(out)
            })();
            let _ = PdhCloseQuery(query);
            result
        }
    }

    /// Every process with its parent and program name.
    fn processes() -> Vec<(u32, u32, String)> {
        let mut out = Vec::new();
        // SAFETY: a ToolHelp snapshot this function owns and closes; the entry struct has its
        // size set as the API requires.
        unsafe {
            let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                return out;
            };
            let mut entry = PROCESSENTRY32W {
                dwSize: u32::try_from(std::mem::size_of::<PROCESSENTRY32W>()).unwrap_or(0),
                ..Default::default()
            };
            let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
            while more {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
                out.push((entry.th32ProcessID, entry.th32ParentProcessID, name));
                more = Process32NextW(snapshot, &mut entry).is_ok();
            }
            let _ = CloseHandle(snapshot);
        }
        out
    }
}

#[cfg(not(windows))]
mod platform {
    use super::GpuMemory;

    pub(super) fn read() -> Option<GpuMemory> {
        let out = std::process::Command::new("nvidia-smi")
            .args([
                "--query-compute-apps=pid,used_memory",
                "--format=csv,noheader,nounits",
            ])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let bytes = super::compute_apps(&String::from_utf8_lossy(&out.stdout));
        Some(GpuMemory::from_parts(bytes, processes()))
    }

    /// Parent and name of every process, from `/proc/<pid>/stat`.
    fn processes() -> Vec<(u32, u32, String)> {
        let Ok(dir) = std::fs::read_dir("/proc") else {
            return Vec::new();
        };
        dir.filter_map(|entry| {
            let pid: u32 = entry.ok()?.file_name().to_str()?.parse().ok()?;
            let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
            // "pid (name) state ppid ...": the name may hold spaces, so split at the last ')'.
            let open = stat.find('(')?;
            let close = stat.rfind(')')?;
            let name = stat[open + 1..close].to_owned();
            let parent = stat[close + 1..].split_whitespace().nth(1)?.parse().ok()?;
            Some((pid, parent, name))
        })
        .collect()
    }
}

/// `nvidia-smi --query-compute-apps=pid,used_memory --format=csv,noheader,nounits` lines as
/// bytes per process; "[N/A]" lines are skipped.
#[must_use]
pub fn compute_apps(text: &str) -> HashMap<u32, u64> {
    let mut out: HashMap<u32, u64> = HashMap::new();
    for line in text.lines() {
        let mut parts = line.split(',').map(str::trim);
        let (Some(pid), Some(mb)) = (parts.next(), parts.next()) else {
            continue;
        };
        if let (Ok(pid), Ok(mb)) = (pid.parse::<u32>(), mb.parse::<u64>()) {
            *out.entry(pid).or_default() += mb * MIB;
        }
    }
    out
}

#[cfg(test)]
#[path = "gpu_memory_tests.rs"]
mod tests;
