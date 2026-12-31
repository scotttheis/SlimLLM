//! Updating the Mac app: the whole `SlimLLM.app` is replaced, because its signature covers
//! every file in it. The new one is made ready beside the old one, checked, and only then
//! takes its place.

use std::io::Read;
use std::path::{Component, Path, PathBuf};

use super::{MAX_FILE, damaged};

/// What a replaced app is renamed to (hidden in Finder), before its number.
const OLD: &str = ".replaced-";
const NEW: &str = ".new";

/// The app the program in `program_dir` belongs to: `<any name>.app/Contents/MacOS`.
pub(super) fn bundle(program_dir: &Path) -> Option<PathBuf> {
    let contents = program_dir.parent()?;
    let app = contents.parent()?;
    let named = program_dir.file_name()? == "MacOS" && contents.file_name()? == "Contents";
    (named && app.extension()? == "app").then(|| app.to_path_buf())
}

/// Why the app cannot be replaced where it is, before anything is downloaded.
pub(super) fn check_place(program_dir: &Path) -> Result<PathBuf, String> {
    let app = bundle(program_dir).ok_or(
        "This copy is not the SlimLLM app, so it cannot update itself. Get the new version from \
         the download page.",
    )?;
    // macOS runs an app that was never moved from a hidden read-only copy ("translocation").
    let hidden = app
        .components()
        .any(|part| part.as_os_str() == "AppTranslocation");
    if hidden || app.starts_with("/Volumes") {
        return Err(
            "Move SlimLLM to your Applications folder first and open it from there. Then it can \
             update itself."
                .to_owned(),
        );
    }
    Ok(app)
}

/// Unpacks the archive into `into`; returns the one app folder it must hold.
pub(super) fn unpack(archive: &Path, into: &Path, main: &str) -> Result<PathBuf, String> {
    let file = std::fs::File::open(archive).map_err(|e| damaged(&e))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| damaged(&e))?;
    let mut app: Option<PathBuf> = None;
    for index in 0..zip.len() {
        let entry = zip.by_index(index).map_err(|e| damaged(&e))?;
        let name = entry.name().map_err(|e| damaged(&e))?.into_owned();
        let top = inside(&name)
            .filter(|_| !entry.is_symlink())
            .ok_or_else(|| damaged(&format!("unexpected file {name}")))?;
        if app.get_or_insert_with(|| top.clone()) != &top {
            return Err(damaged(&"more than one app"));
        }
        let target = into.join(&name);
        if entry.is_dir() {
            std::fs::create_dir_all(&target).map_err(|e| damaged(&e))?;
            continue;
        }
        if let Some(folder) = target.parent() {
            std::fs::create_dir_all(folder).map_err(|e| damaged(&e))?;
        }
        let runs = entry.unix_mode().is_some_and(|mode| mode & 0o111 != 0);
        let mut out = std::fs::File::create(&target).map_err(|e| damaged(&e))?;
        std::io::copy(&mut entry.take(MAX_FILE), &mut out).map_err(|e| damaged(&e))?;
        if runs {
            super::make_runnable(&target).map_err(|e| damaged(&e))?;
        }
    }
    let app = into.join(app.ok_or_else(|| damaged(&"it is empty"))?);
    let program = app.join("Contents/MacOS").join(main);
    if !program.is_file() || !app.join("Contents/Info.plist").is_file() {
        return Err(damaged(&format!("{main} is missing")));
    }
    Ok(app)
}

/// The app folder a path of the archive is in; `None` for a path that leads anywhere else.
fn inside(name: &str) -> Option<PathBuf> {
    if name.contains(['\\', ':']) {
        return None;
    }
    let mut parts = Path::new(name).components();
    let Some(Component::Normal(top)) = parts.next() else {
        return None;
    };
    let plain = parts.all(|part| matches!(part, Component::Normal(_)));
    let top = PathBuf::from(top);
    (plain && top.extension().is_some_and(|end| end == "app")).then_some(top)
}

/// `.<name of the app><end>` beside it.
fn beside(app: &Path, end: &str) -> PathBuf {
    let name = app.file_name().unwrap_or_default().to_string_lossy();
    app.with_file_name(format!(".{name}{end}"))
}

/// Puts `new` in the place of `app`. `check` looks at the finished copy first. Whatever goes
/// wrong, the old app stays or comes back.
pub(super) fn swap(
    new: &Path,
    app: &Path,
    check: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(), String> {
    let ready = beside(app, NEW);
    let result = prepare(new, &ready)
        .map_err(|e| refused(&e))
        .and_then(|()| check(&ready))
        .and_then(|()| exchange(&ready, app).map_err(|e| refused(&e)));
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&ready);
    }
    result
}

fn prepare(new: &Path, ready: &Path) -> std::io::Result<()> {
    if ready.exists() {
        std::fs::remove_dir_all(ready)?;
    }
    copy_folder(new, ready)
}

fn copy_folder(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_folder(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

fn exchange(ready: &Path, app: &Path) -> std::io::Result<()> {
    let old = (1..)
        .map(|n| beside(app, &format!("{OLD}{n}")))
        .find(|path| !path.exists())
        .unwrap_or_else(|| beside(app, OLD));
    std::fs::rename(app, &old)?;
    std::fs::rename(ready, app).inspect_err(|_| {
        let _ = std::fs::rename(&old, app);
    })
}

fn refused(error: &std::io::Error) -> String {
    let help = if error.kind() == std::io::ErrorKind::PermissionDenied {
        " macOS did not allow it. Open System Settings > Privacy & Security > App Management, \
         turn SlimLLM on, and try again."
    } else {
        ""
    };
    format!("SlimLLM could not be replaced ({error}); the old version is still in place.{help}")
}

/// macOS refuses to start an app whose files do not match its signature.
pub(super) fn check_signature(app: &Path) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Ok(());
    }
    let checked = std::process::Command::new("/usr/bin/codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(app)
        .output();
    match checked {
        Ok(output) if output.status.success() => Ok(()),
        Ok(output) => Err(damaged(&String::from_utf8_lossy(&output.stderr).trim())),
        Err(error) => Err(format!("the new version could not be checked: {error}")),
    }
}

/// Deletes the apps earlier updates left behind.
pub(super) fn remove_leftovers(app: &Path) {
    let Some(entries) = app.parent().and_then(|folder| folder.read_dir().ok()) else {
        return;
    };
    let old = beside(app, OLD);
    let old = old.file_name().unwrap_or_default().to_string_lossy();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let number = name.strip_prefix(&*old).map(str::parse::<u32>);
        if matches!(number, Some(Ok(_))) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
#[path = "updates_app_tests.rs"]
mod tests;
