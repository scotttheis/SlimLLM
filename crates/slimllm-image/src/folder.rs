//! The folder of the created pictures: where it is, and showing it in the file manager. The
//! window's Folder button and the `image_folder` MCP tool both call this.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::error::Result;
use crate::store::Store;

impl Store {
    /// The full path of the folder that holds the pictures, created when it does not exist.
    pub fn pictures_folder(&self) -> Result<PathBuf> {
        let folder = std::path::absolute(self.conversations_dir())?;
        std::fs::create_dir_all(&folder)?;
        Ok(folder)
    }
}

/// Shows `folder` in the system's file manager, without a shell. Does not wait for it.
pub fn show_folder(folder: &Path) -> Result<()> {
    let mut child = file_manager(folder)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // Reap the file-manager launcher when it exits.
    std::thread::spawn(move || child.wait());
    Ok(())
}

#[cfg(windows)]
fn file_manager(folder: &Path) -> Command {
    use std::os::windows::process::CommandExt;
    let mut command = Command::new("explorer.exe");
    // Always quoted: explorer splits an unquoted path at commas. Windows names have no quotes.
    let mut quoted = std::ffi::OsString::from("\"");
    quoted.push(folder);
    quoted.push("\"");
    command.raw_arg(quoted);
    command
}

#[cfg(target_os = "macos")]
fn file_manager(folder: &Path) -> Command {
    let mut command = Command::new("open");
    command.arg(folder);
    command
}

#[cfg(not(any(windows, target_os = "macos")))]
fn file_manager(folder: &Path) -> Command {
    let mut command = Command::new("xdg-open");
    command.arg(folder);
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_folder_is_created_once_and_absolute() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = Store::new(dir.path().join("images"));
        let folder = store.pictures_folder().expect("made");
        assert!(folder.is_dir() && folder.is_absolute());
        assert!(folder.ends_with("conversations"));
        assert_eq!(store.pictures_folder().expect("again"), folder);
    }

    #[test]
    fn the_file_manager_gets_the_folder_as_one_argument() {
        let command = file_manager(Path::new("some, folder"));
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args.len(), 1);
        assert!(args[0].to_string_lossy().contains("some, folder"));
        #[cfg(target_os = "macos")]
        assert_eq!(command.get_program(), "open");
    }
}
