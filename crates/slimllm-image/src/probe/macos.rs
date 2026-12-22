use std::process::Command;
use std::sync::OnceLock;

use objc2_metal::{MTLCreateSystemDefaultDevice, MTLDevice};

use super::Memory;

const MIB: u64 = 1024 * 1024;

fn output(program: &str, args: &[&str]) -> Option<String> {
    let result = Command::new(program)
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .ok()?;
    result
        .status
        .success()
        .then(|| String::from_utf8_lossy(&result.stdout).into_owned())
}

fn available_percent(text: &str) -> Option<u64> {
    let value = text
        .lines()
        .find_map(|line| line.strip_prefix("System-wide memory free percentage:"))?;
    let percent: u64 = value.trim().strip_suffix('%')?.trim().parse().ok()?;
    (percent <= 100).then_some(percent)
}

pub(super) fn read() -> Option<Memory> {
    static SIZES: OnceLock<(u64, u64)> = OnceLock::new();
    let (system_mib, metal_mib) = if let Some(sizes) = SIZES.get() {
        *sizes
    } else {
        let total = output("/usr/sbin/sysctl", &["-n", "hw.memsize"])?;
        let system_mib = total.trim().parse::<u64>().ok()? / MIB;
        let metal_mib = MTLCreateSystemDefaultDevice()?.recommendedMaxWorkingSetSize() / MIB;
        *SIZES.get_or_init(|| (system_mib, metal_mib.min(system_mib)))
    };
    let pressure = output("/usr/bin/memory_pressure", &["-Q"])?;
    let shared_free = system_mib * available_percent(&pressure)? / 100;
    Some(Memory {
        vram_total_mib: u32::try_from(metal_mib).ok()?,
        vram_free_mib: u32::try_from(shared_free.min(metal_mib)).ok()?,
        ram_free_mib: u32::try_from(shared_free).ok()?,
    })
}

pub(super) fn process_vram_mib(pid: u32) -> u32 {
    // The engine uses unified memory. Its RSS is an estimate of its share, not a
    // separate GPU allocation counter.
    output("/bin/ps", &["-p", &pid.to_string(), "-o", "rss="])
        .and_then(|text| text.trim().parse::<u32>().ok())
        .map_or(0, |kb| kb / 1024)
}

#[cfg(test)]
mod tests {
    use super::available_percent;

    #[test]
    fn reads_the_system_memory_percentage() {
        assert_eq!(
            available_percent("The system has 16 GB.\nSystem-wide memory free percentage: 42%\n"),
            Some(42)
        );
        assert_eq!(
            available_percent("System-wide memory free percentage: 101%"),
            None
        );
        assert_eq!(available_percent(""), None);
    }
}
