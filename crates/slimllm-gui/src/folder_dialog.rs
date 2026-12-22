//! A native "choose a folder" dialog, started as the system's own program so the app needs
//! no extra library. Blocks until the dialog closes, so call it off the window's thread.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Asks the user for a folder, starting at `start`. `None` when cancelled or when no dialog
/// program exists (the reason is logged).
pub fn pick_folder(start: &Path) -> Option<PathBuf> {
    run_folder_dialog(dialog_command(
        start,
        "Choose the folder with your models (subfolders are searched too)",
        "Choose the models folder",
        false,
    ))
}

/// Asks where SlimLLM should keep downloaded engines and models.
pub fn pick_install_folder(start: &Path) -> Option<PathBuf> {
    run_folder_dialog(dialog_command(
        start,
        "Choose where SlimLLM keeps engines and models",
        "Choose SlimLLM files folder",
        true,
    ))
}

/// Asks for the user's folder of voice recordings.
pub fn pick_voice_folder(start: &Path) -> Option<PathBuf> {
    run_folder_dialog(dialog_command(
        start,
        "Choose the folder with your voice samples (.wav files)",
        "Choose the voice samples folder",
        false,
    ))
}

/// Asks where finished pictures should be copied; the dialog can make a new folder.
pub fn pick_output_folder(start: &Path) -> Option<PathBuf> {
    let title = "Pick the Output folder for your pictures";
    run_folder_dialog(dialog_command(start, title, title, true))
}

fn run_folder_dialog(mut command: Command) -> Option<PathBuf> {
    let output = command.stdin(Stdio::null()).stderr(Stdio::null()).output();
    let output = match output {
        Ok(output) => output,
        Err(error) => {
            tracing::warn!("cannot open the folder dialog: {error}");
            return None;
        }
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let text = text.trim();
    (output.status.success() && !text.is_empty()).then(|| PathBuf::from(text))
}

/// Asks for an output file, starting at `start` and prefilled with `default_name`.
/// Blocks until the save dialog closes, so call it off the window's thread.
pub fn pick_save_file(start: &Path, default_name: &str, extensions: &[&str]) -> Option<PathBuf> {
    let output = save_command(start, default_name, extensions)
        .stdin(Stdio::null())
        .stderr(Stdio::piped())
        .output();
    let output = match output {
        Ok(output) => output,
        Err(error) => {
            tracing::warn!("cannot open the save dialog: {error}");
            return None;
        }
    };
    if !output.status.success() {
        tracing::warn!(status = %output.status, error = %String::from_utf8_lossy(&output.stderr), "save dialog failed");
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let text = text.trim();
    (output.status.success() && !text.is_empty()).then(|| PathBuf::from(text))
}

/// Asks for one existing file with the supplied extensions. Blocks until closed, so callers
/// must run it on a background thread.
pub fn pick_open_file(start: &Path, extensions: &[&str]) -> Option<PathBuf> {
    let output = open_file_command(start, extensions)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    let output = match output {
        Ok(output) => output,
        Err(error) => {
            tracing::warn!("cannot open the file dialog: {error}");
            return None;
        }
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let text = text.trim();
    (output.status.success() && !text.is_empty()).then(|| PathBuf::from(text))
}

/// Asks the user for one or more chat files (`.json`), starting at `start`. Empty when
/// cancelled or when no dialog program exists.
pub fn pick_chat_files(start: &Path) -> Vec<PathBuf> {
    let output = files_command(start)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    let output = match output {
        Ok(output) => output,
        Err(error) => {
            tracing::warn!("cannot open the file dialog: {error}");
            return Vec::new();
        }
    };
    if !output.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(PathBuf::from)
        .collect()
}

#[cfg(windows)]
fn files_command(start: &Path) -> Command {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let script = "[Console]::OutputEncoding = [Text.Encoding]::UTF8; \
        Add-Type -AssemblyName System.Windows.Forms; \
        $d = New-Object System.Windows.Forms.OpenFileDialog; \
        $d.Title = 'Import chats'; \
        $d.Filter = 'Chat files (*.json;*.txt)|*.json;*.txt|All files (*.*)|*.*'; \
        $d.Multiselect = $true; \
        if (Test-Path -LiteralPath $env:SLIMLLM_START) { $d.InitialDirectory = $env:SLIMLLM_START }; \
        $top = New-Object System.Windows.Forms.Form -Property @{TopMost = $true}; \
        if ($d.ShowDialog($top) -eq 'OK') { [Console]::Out.Write(($d.FileNames -join [Environment]::NewLine)) }";
    let mut command = Command::new("powershell");
    command
        .args(["-NoProfile", "-STA", "-Command", script])
        .env("SLIMLLM_START", start)
        .stdout(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW);
    command
}

#[cfg(windows)]
fn save_command(start: &Path, default_name: &str, extensions: &[&str]) -> Command {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let script = "[Console]::OutputEncoding = [Text.Encoding]::UTF8; \
        Add-Type -AssemblyName System.Windows.Forms; \
        $d = New-Object System.Windows.Forms.SaveFileDialog; \
        $d.Title = 'Save as'; \
        $d.Filter = $env:SLIMLLM_FILTER; \
        $d.DefaultExt = $env:SLIMLLM_EXTENSION; \
        $d.AddExtension = $true; \
        $d.FileName = $env:SLIMLLM_DEFAULT; \
        if (Test-Path -LiteralPath $env:SLIMLLM_START) { $d.InitialDirectory = $env:SLIMLLM_START }; \
        $top = New-Object System.Windows.Forms.Form -Property @{TopMost = $true}; \
        if ($d.ShowDialog($top) -eq 'OK') { [Console]::Out.Write($d.FileName) }";
    let mut command = Command::new("powershell");
    command
        .args(["-NoProfile", "-STA", "-Command", script])
        .env("SLIMLLM_START", start)
        .env("SLIMLLM_DEFAULT", default_name)
        .env("SLIMLLM_FILTER", windows_filter(extensions))
        .env(
            "SLIMLLM_EXTENSION",
            extensions
                .first()
                .copied()
                .map_or("", |extension| extension.trim_start_matches('.')),
        )
        .stdout(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW);
    command
}

#[cfg(windows)]
fn open_file_command(start: &Path, extensions: &[&str]) -> Command {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let script = "[Console]::OutputEncoding = [Text.Encoding]::UTF8; \
        Add-Type -AssemblyName System.Windows.Forms; \
        $d = New-Object System.Windows.Forms.OpenFileDialog; \
        $d.Title = 'Choose a file'; \
        $d.Filter = $env:SLIMLLM_FILTER; \
        $d.Multiselect = $false; \
        if (Test-Path -LiteralPath $env:SLIMLLM_START) { $d.InitialDirectory = $env:SLIMLLM_START }; \
        $top = New-Object System.Windows.Forms.Form -Property @{TopMost = $true}; \
        if ($d.ShowDialog($top) -eq 'OK') { [Console]::Out.Write($d.FileName) }";
    let mut command = Command::new("powershell");
    command
        .args(["-NoProfile", "-STA", "-Command", script])
        .env("SLIMLLM_START", start)
        .env("SLIMLLM_FILTER", windows_filter(extensions))
        .stdout(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW);
    command
}

#[cfg(not(any(windows, target_os = "macos")))]
fn open_file_command(start: &Path, extensions: &[&str]) -> Command {
    let filter = unix_filter(extensions);
    let mut command = if std::env::var_os("KDE_FULL_SESSION").is_some() {
        let mut command = Command::new("kdialog");
        command.args(["--getopenfilename"]).arg(start).arg(filter);
        command
    } else {
        let mut command = Command::new("zenity");
        command.args(["--file-selection", "--title=Choose a file"]);
        command.arg(format!("--filename={}/", start.display()));
        command.arg(format!("--file-filter={filter}"));
        command
    };
    command.stdout(Stdio::piped());
    command
}

#[cfg(not(windows))]
fn save_command(start: &Path, default_name: &str, extensions: &[&str]) -> Command {
    let initial = start.join(default_name);
    let filter = unix_filter(extensions);
    let mut command = if std::env::var_os("KDE_FULL_SESSION").is_some() {
        let mut command = Command::new("kdialog");
        command.args(["--getsavefilename"]).arg(initial).arg(filter);
        command
    } else {
        let mut command = Command::new("zenity");
        command.args([
            "--file-selection",
            "--save",
            "--confirm-overwrite",
            "--title=Save as",
        ]);
        command.arg(format!("--filename={}", initial.display()));
        command.arg(format!("--file-filter={filter}"));
        command
    };
    command.stdout(Stdio::piped());
    command
}

fn patterns(extensions: &[&str]) -> String {
    extensions
        .iter()
        .map(|extension| format!("*.{}", extension.trim_start_matches('.')))
        .collect::<Vec<_>>()
        .join(";")
}

#[cfg(windows)]
fn windows_filter(extensions: &[&str]) -> String {
    let patterns = patterns(extensions);
    if patterns.is_empty() {
        "All files (*.*)|*.*".into()
    } else {
        format!("Files ({patterns})|{patterns}|All files (*.*)|*.*")
    }
}

#[cfg(not(windows))]
fn unix_filter(extensions: &[&str]) -> String {
    let patterns = patterns(extensions).replace(';', " ");
    if patterns.is_empty() {
        "All files (*)".into()
    } else {
        format!("Files | {patterns}")
    }
}

#[cfg(not(windows))]
fn files_command(start: &Path) -> Command {
    let mut command = if std::env::var_os("KDE_FULL_SESSION").is_some() {
        let mut c = Command::new("kdialog");
        c.args(["--getopenfilename", "--multiple", "--separate-output"]);
        c.arg(start);
        c.arg("*.json *.txt");
        c
    } else {
        let mut c = Command::new("zenity");
        c.args([
            "--file-selection",
            "--multiple",
            "--separator=\n",
            "--title=Import chats",
        ]);
        c.arg(format!("--filename={}/", start.display()));
        c
    };
    command.stdout(Stdio::piped());
    command
}

#[cfg(windows)]
fn dialog_command(start: &Path, title: &str, _window: &str, new_folder: bool) -> Command {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let script = "[Console]::OutputEncoding = [Text.Encoding]::UTF8; \
        Add-Type -AssemblyName System.Windows.Forms; \
        $d = New-Object System.Windows.Forms.FolderBrowserDialog; \
        $d.Description = $env:SLIMLLM_TITLE; \
        $d.ShowNewFolderButton = $env:SLIMLLM_NEW_FOLDER -eq '1'; \
        if (Test-Path -LiteralPath $env:SLIMLLM_START) { $d.SelectedPath = $env:SLIMLLM_START }; \
        $top = New-Object System.Windows.Forms.Form -Property @{TopMost = $true}; \
        if ($d.ShowDialog($top) -eq 'OK') { [Console]::Out.Write($d.SelectedPath) }";
    let mut command = Command::new("powershell");
    command
        .args(["-NoProfile", "-STA", "-Command", script])
        .env("SLIMLLM_START", start)
        .env("SLIMLLM_TITLE", title)
        .env("SLIMLLM_NEW_FOLDER", if new_folder { "1" } else { "0" })
        .stdout(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW);
    command
}

#[cfg(not(any(windows, target_os = "macos")))]
fn dialog_command(start: &Path, _description: &str, window: &str, _new_folder: bool) -> Command {
    let mut command = if std::env::var_os("KDE_FULL_SESSION").is_some() {
        let mut c = Command::new("kdialog");
        c.arg("--getexistingdirectory").arg(start);
        c
    } else {
        let mut c = Command::new("zenity");
        c.args(["--file-selection", "--directory"]);
        c.arg(format!("--title={window}"));
        c.arg(format!("--filename={}/", start.display()));
        c
    };
    command.stdout(Stdio::piped());
    command
}

#[cfg(target_os = "macos")]
fn mac_dialog(script: &str, start: &Path) -> Command {
    let mut command = Command::new("/usr/bin/osascript");
    command.args(["-e", script]);
    if let Ok(start) = start.canonicalize() {
        command.arg(start);
    } else {
        command.arg("/");
    }
    command.stdout(Stdio::piped());
    command
}

#[cfg(target_os = "macos")]
fn dialog_command(start: &Path, description: &str, _window: &str, _new_folder: bool) -> Command {
    let script = r#"on run argv
        set startFolder to POSIX file (item 1 of argv) as alias
        return POSIX path of (choose folder with prompt (item 2 of argv) default location startFolder)
    end run"#;
    let mut command = mac_dialog(script, start);
    command.arg(description);
    command
}

#[cfg(target_os = "macos")]
fn open_file_command(start: &Path, extensions: &[&str]) -> Command {
    let script = r#"on run argv
        set startFolder to POSIX file (item 1 of argv) as alias
        if (count argv) is greater than 1 then
            set fileTypes to items 2 thru -1 of argv
            set picked to choose file of type fileTypes default location startFolder
        else
            set picked to choose file default location startFolder
        end if
        return POSIX path of picked
    end run"#;
    let mut command = mac_dialog(script, start);
    command.args(
        extensions
            .iter()
            .map(|extension| extension.trim_start_matches('.')),
    );
    command
}

#[cfg(test)]
mod tests {
    use super::patterns;

    #[test]
    fn save_dialog_extensions_become_filename_patterns() {
        assert_eq!(patterns(&["mp3", ".m4b"]), "*.mp3;*.m4b");
        assert!(patterns(&[]).is_empty());
    }
}
