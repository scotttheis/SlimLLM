use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use slimllm_audio::book::{BookSettings, valid_book_name};
use slimllm_audio::session::Session;
use tokio::runtime::Handle;

use crate::audio_book::{BookAction, BookReply};
use crate::backend::ReplySender;
use crate::state::Reply;

pub(crate) fn perform(rt: &Handle, tx: ReplySender, action: BookAction) {
    match action {
        BookAction::OpenDialog => background(rt, tx, || match pick_audio_file() {
            Ok(Some(path)) => imported(import_path(&path)),
            Ok(None) => BookReply::ImportCancelled,
            Err(error) => imported(Err(error)),
        }),
        BookAction::PasteClipboard => background(rt, tx, || {
            imported(read_clipboard_text().and_then(|text| import_pasted_text(None, &text)))
        }),
        BookAction::ImportPath(path) => background(rt, tx, move || imported(import_path(&path))),
        BookAction::PasteText(text) => {
            background(rt, tx, move || imported(import_pasted_text(None, &text)));
        }
        BookAction::Regen(_) => {}
    }
}

fn background(rt: &Handle, tx: ReplySender, work: impl FnOnce() -> BookReply + Send + 'static) {
    let _task = rt.spawn_blocking(move || {
        tx.send(0, Reply::AudioBook(work()));
    });
}

fn imported(result: Result<Session, String>) -> BookReply {
    BookReply::ImportFinished(result)
}

fn import_path(path: &Path) -> Result<Session, String> {
    let extension = match path.extension().and_then(OsStr::to_str) {
        Some(extension) => extension.to_ascii_lowercase(),
        None => String::new(),
    };
    let source = match extension.as_str() {
        "txt" => {
            slimllm_audio::import_txt::read_text_file(path).map_err(|error| error.to_string())?
        }
        "epub" => {
            slimllm_audio::import_epub::read_epub(path)
                .map_err(|error| error.to_string())?
                .text
        }
        _ => return Err("Only .txt and .epub files can be opened.".into()),
    };
    let name = path
        .file_stem()
        .and_then(OsStr::to_str)
        .filter(|name| !name.trim().is_empty())
        .ok_or_else(|| "Could not get a book name from the file name.".to_owned())?;
    if !valid_book_name(name) {
        return Err(format!("Invalid book name in file name: {name}"));
    }
    create_session(name, source)
}

fn import_pasted_text(html: Option<&str>, plain: &str) -> Result<Session, String> {
    let text = slimllm_audio::paste::paste_to_text(html, plain);
    if text.trim().is_empty() {
        return Err("Clipboard is empty.".into());
    }
    create_session("Pasted Text", text)
}

fn create_session(name: &str, source: String) -> Result<Session, String> {
    Session::from_text(name, source, BookSettings::default(), None)
        .map_err(|error| error.to_string())
}

#[cfg(windows)]
fn pick_audio_file() -> Result<Option<PathBuf>, String> {
    Ok(crate::native_open::pick_file(
        "Open a book",
        &[
            ("Books (*.txt;*.epub)", "*.txt;*.epub"),
            ("All files (*.*)", "*.*"),
        ],
    ))
}

#[cfg(not(windows))]
fn pick_audio_file() -> Result<Option<PathBuf>, String> {
    let output = audio_file_dialog_command()
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| "Could not open the book file dialog.".to_owned())?;
    if !output.status.success() {
        return Ok(None);
    }
    let path = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    Ok((!path.is_empty()).then(|| PathBuf::from(path)))
}

#[cfg(not(windows))]
fn audio_file_dialog_command() -> Command {
    let mut command = if std::env::var_os("KDE_FULL_SESSION").is_some() {
        let mut command = Command::new("kdialog");
        command.args(["--getopenfilename", "", "*.txt *.epub"]);
        command
    } else {
        let mut command = Command::new("zenity");
        command.args([
            "--file-selection",
            "--title=Open a book",
            "--file-filter=Books | *.txt *.epub",
        ]);
        command
    };
    command.stdout(Stdio::piped());
    command
}

fn read_clipboard_text() -> Result<String, String> {
    let output = clipboard_command()
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| "Could not read the clipboard.".to_owned())?;
    if !output.status.success() {
        return Err("Could not read the clipboard.".into());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(windows)]
fn clipboard_command() -> Command {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let script = "[Console]::OutputEncoding = [Text.Encoding]::UTF8; \
        Add-Type -AssemblyName System.Windows.Forms; \
        [Console]::Out.Write([Windows.Forms.Clipboard]::GetText())";
    let mut command = Command::new("powershell");
    command
        .args(["-NoProfile", "-STA", "-Command", script])
        .stdout(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW);
    command
}

#[cfg(not(windows))]
fn clipboard_command() -> Command {
    #[cfg(target_os = "macos")]
    let mut command = Command::new("pbpaste");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        Command::new("wl-paste")
    } else {
        let mut command = Command::new("xclip");
        command.args(["-selection", "clipboard", "-o"]);
        command
    };
    command.stdout(Stdio::piped());
    command
}

#[cfg(test)]
#[path = "audio_import_tests.rs"]
mod tests;
