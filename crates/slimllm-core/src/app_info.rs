//! What the About window and the Help menu say, shared with the MCP tools `app_info` and
//! `open_link` (Rule 17): version, computer details, license, notices, keys and the few web
//! addresses they open.

/// This build's version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GITHUB_URL: &str = "https://github.com/scotttheis/SlimLLM";
pub const REPORT_URL: &str =
    "https://github.com/scotttheis/SlimLLM/issues/new?template=bug_report.yml";
pub const SUPPORT_URL: &str = "https://ko-fi.com/scotttheis";
pub const DOWNLOAD_URL: &str = "https://github.com/scotttheis/SlimLLM/releases/latest";
/// Where a Hugging Face token is made.
pub const TOKEN_URL: &str = "https://huggingface.co/settings/tokens";
pub const LICENSE_TEXT: &str = include_str!("../../../LICENSE");
pub const NOTICES_TEXT: &str = include_str!("../../../THIRD_PARTY_NOTICES.md");

/// Every key the window reacts to: (key, where, what). One table, shown by Help > Keyboard.
pub const KEYS: &[(&str, &str, &str)] = &[
    ("Enter / Ctrl+Enter", "input box", "send"),
    ("Shift+Enter", "input box", "new line"),
    ("Esc", "while answering", "stop the answer"),
    ("Esc", "in a dialog", "Deny / Refuse / Cancel"),
    ("Esc", "ribbon open, nothing else", "close the ribbon"),
    (
        "Tab, Shift+Tab",
        "anywhere",
        "move between buttons and fields",
    ),
    ("Enter, Space", "on a button", "press it"),
];

/// Audio's Help page: (step, what to do).
pub const AUDIO_STEPS: &[(&str, &str)] = &[
    (
        "Open a book",
        "Use Open Text / EPUB or Paste Text on the left, or Tools to open a saved book.",
    ),
    (
        "Add narrators",
        "Choose a loaded-engine preset, a WAV clip of at least 3 seconds, or a converted voice prompt.",
    ),
    (
        "Assign a narrator",
        "Click any part of a line's row other than a button or narrator dropdown to select it, then click a narrator in the right-hand list or use its narrator menu. Ctrl-click selects lines and Shift-click selects a range.",
    ),
    (
        "Generate",
        "Load a model on the right, then press Generate All or Generate Selected Line.",
    ),
    (
        "Export",
        "Pick MP3 or M4B at the bottom left and press Export Audiobook.",
    ),
];

/// Audio's Help page: (key, what it does).
pub const AUDIO_KEYS: &[(&str, &str)] = &[
    ("Ctrl+S", "Save the current working book."),
    ("Ctrl-click", "Select or deselect one line."),
    ("Shift-click", "Select a range of lines."),
];

/// The text Copy info puts on the clipboard. No folder paths: they hold the user's name.
#[must_use]
pub fn info_text(gpu: Option<&str>) -> String {
    let mut text = format!("SlimLLM {VERSION}\nOS: {}", os_name());
    if let Some(gpu) = gpu.filter(|g| !g.is_empty()) {
        text.push_str(&format!("\nGPU: {gpu}"));
    }
    if let Ok(threads) = std::thread::available_parallelism() {
        text.push_str(&format!("\nCPU threads: {threads}"));
    }
    if let Some(built) = build_date() {
        text.push_str(&format!("\nBuilt: {built}"));
    }
    text
}

/// A command's output, without a console window.
fn quiet_output(program: &str, args: &[&str]) -> Option<String> {
    let mut command = std::process::Command::new(program);
    command.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let output = command.output().ok().filter(|o| o.status.success())?;
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Such as "Windows 10 (build 19045)".
#[must_use]
pub fn os_name() -> String {
    if cfg!(windows)
        && let Some(build) = quiet_output("cmd", &["/c", "ver"]).and_then(|v| windows_build(&v))
    {
        let name = if build >= 22_000 { 11 } else { 10 };
        return format!("Windows {name} (build {build})");
    }
    if cfg!(target_os = "macos")
        && let Some(version) = quiet_output("sw_vers", &["-productVersion"])
    {
        return format!("macOS {}", version.trim());
    }
    if cfg!(target_os = "linux")
        && let Ok(release) = std::fs::read_to_string("/etc/os-release")
        && let Some(name) = linux_name(&release)
    {
        return name;
    }
    std::env::consts::OS.to_owned()
}

/// The `PRETTY_NAME` line of `/etc/os-release`.
fn linux_name(release: &str) -> Option<String> {
    release
        .lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="))
        .map(|name| name.trim_matches('"').to_owned())
}

/// The build number in `ver`'s "[Version 10.0.19045.1234]".
fn windows_build(ver: &str) -> Option<u32> {
    ver.split_once("10.0.")?
        .1
        .split(['.', ']'])
        .next()?
        .parse()
        .ok()
}

/// The graphics card as "name, 24 GB, driver 576.57", or the Apple chip on a Mac; empty when
/// the system has no answer.
#[must_use]
pub fn gpu() -> String {
    let found = if cfg!(target_os = "macos") {
        apple_chip()
    } else {
        nvidia_card()
    };
    found.unwrap_or_default()
}

fn nvidia_card() -> Option<String> {
    let query = "--query-gpu=name,memory.total,driver_version";
    let csv = quiet_output("nvidia-smi", &[query, "--format=csv,noheader,nounits"])?;
    gpu_line(&csv)
}

/// Such as "Apple M3 Pro, 36 GB shared memory".
fn apple_chip() -> Option<String> {
    let chip = quiet_output("sysctl", &["-n", "machdep.cpu.brand_string"])?;
    let bytes: u64 = quiet_output("sysctl", &["-n", "hw.memsize"])?
        .trim()
        .parse()
        .ok()?;
    Some(format!("{}, {} GB shared memory", chip.trim(), bytes >> 30))
}

/// "name, MiB, driver" as "name, 24 GB, driver 576.57".
fn gpu_line(csv: &str) -> Option<String> {
    let mut parts = csv.lines().next()?.split(',').map(str::trim);
    let (name, mib, driver) = (parts.next()?, parts.next()?, parts.next()?);
    let gb = (mib.parse::<u32>().ok()? + 512) / 1024;
    Some(format!("{name}, {gb} GB, driver {driver}"))
}

/// The date the running program file was made, such as "Dec 20, 2026".
#[must_use]
pub fn build_date() -> Option<String> {
    let modified = std::env::current_exe()
        .ok()?
        .metadata()
        .ok()?
        .modified()
        .ok()?;
    let seconds = modified
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    Some(calendar_date(seconds / 86_400))
}

/// Days since 1970-01-01 as "Mon D, YYYY" (Howard Hinnant's civil date).
fn calendar_date(days: u64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + u64::from(month <= 2);
    let name = MONTHS
        .get(usize::try_from(month - 1).unwrap_or(0))
        .copied()
        .unwrap_or("Jan");
    format!("{name} {day}, {year}")
}

/// Opens `url` in the default browser. Callers pass only addresses they trust.
///
/// # Errors
/// When the browser helper cannot be started.
pub fn open_in_browser(url: &str) -> std::io::Result<()> {
    let mut command = if cfg!(windows) {
        let mut command = std::process::Command::new("rundll32");
        command.args(["url.dll,FileProtocolHandler", url]);
        command
    } else {
        let program = if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        let mut command = std::process::Command::new(program);
        command.arg(url);
        command
    };
    crate::engine::process::hide_std(&mut command);
    command.spawn().map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn details_are_read_and_written_plainly() {
        assert_eq!(calendar_date(0), "Jan 1, 1970");
        assert_eq!(calendar_date(11_016), "Feb 29, 2000");
        assert_eq!(
            windows_build("Microsoft Windows [Version 10.0.19045.1]"),
            Some(19045)
        );
        assert_eq!(
            gpu_line("NVIDIA GeForce RTX 3090, 24576, 576.57\n").as_deref(),
            Some("NVIDIA GeForce RTX 3090, 24 GB, driver 576.57")
        );
        let text = info_text(Some("card"));
        assert!(
            text.starts_with(&format!("SlimLLM {VERSION}\nOS: ")),
            "{text}"
        );
        assert!(text.contains("GPU: card"), "{text}");
    }
}
