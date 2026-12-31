//! Checked filesystem operations for saved books and session working copies.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use tempfile::{Builder, TempDir};

use crate::Result;
use crate::book::{Book, LineStatus, SavedBook, book_error, validate_document};
use crate::book_recovery;

pub(crate) fn load_book_with_source(folder: &Path) -> Result<(Book, String)> {
    let folder = resolved_target(folder, false)?;
    book_recovery::recover_folder(&folder, |target| load_book_unrecovered(target).map(|_| ()))?;
    load_book_unrecovered(&folder)
}

fn load_book_unrecovered(folder: &Path) -> Result<(Book, String)> {
    ensure_real_directory(folder)?;
    validate_tree(folder)?;

    let manifest_path = folder.join("book.json");
    let bytes = read_regular_file(&manifest_path)?;
    let book: Book =
        serde_json::from_slice(&bytes).map_err(|error| book_error(&manifest_path, error))?;
    let source_path = folder.join("source.txt");
    let source_bytes = read_regular_file(&source_path)?;
    let source =
        String::from_utf8(source_bytes).map_err(|error| book_error(&source_path, error))?;
    validate_document(&book, &source, &manifest_path)?;
    validate_audio_files(&book, folder)?;
    Ok((book, source))
}

pub(crate) fn list_books(books_dir: &Path) -> Result<Vec<SavedBook>> {
    book_recovery::recover_pending_in(books_dir, |target| {
        load_book_unrecovered(target).map(|_| ())
    })?;
    let entries = match fs::read_dir(books_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(book_error(books_dir, error)),
    };
    let mut books = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| book_error(books_dir, error))?;
        let folder = entry.path();
        if book_recovery::is_transaction_path(&folder) {
            continue;
        }
        if !entry
            .file_type()
            .map_err(|error| book_error(&folder, error))?
            .is_dir()
        {
            continue;
        }
        if !exists(&folder.join("book.json"))? {
            continue;
        }
        let (book, _) = load_book_with_source(&folder)?;
        books.push(SavedBook {
            name: book.name,
            path: folder,
        });
    }
    books.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(books)
}

pub(crate) fn copy_book_folder(source: &Path, destination: &Path) -> Result<()> {
    validate_tree(source)?;
    copy_tree_contents(source, destination)
}

pub(crate) fn save_folder_atomic(
    book: &Book,
    source: &str,
    working_folder: &Path,
    target: &Path,
) -> Result<()> {
    validate_document(book, source, target)?;
    let working_folder =
        fs::canonicalize(working_folder).map_err(|error| book_error(working_folder, error))?;
    validate_tree(&working_folder)?;
    let target = resolved_target(target, true)?;
    if target == working_folder
        || target.starts_with(&working_folder)
        || working_folder.starts_with(&target)
    {
        return Err(book_error(
            &target,
            "save destination cannot overlap the private working folder",
        ));
    }
    book_recovery::recover_folder(&target, |folder| load_book_unrecovered(folder).map(|_| ()))?;
    let parent = target
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or_else(|| book_error(&target, "target folder has no parent"))?;
    if target.file_name().is_none() {
        return Err(book_error(&target, "target must be a book folder"));
    }
    fs::create_dir_all(parent).map_err(|error| book_error(parent, error))?;

    if exists(&target)? {
        ensure_same_book(book, &target)?;
    }
    let staging = tempdir_in(parent, ".slimllm-book-save-")?;
    if exists(&target)? {
        ensure_real_directory(&target)?;
        validate_tree(&target)?;
        copy_tree_contents(&target, staging.path())?;
    }
    // Sound is written to disk for good by Export only.
    let book = &without_new_audio(book, &working_folder, &target)?;
    copy_tree_except(
        &working_folder,
        staging.path(),
        Some(&working_folder.join("audio")),
    )?;

    let audio_dir = staging.path().join("audio");
    fs::create_dir_all(&audio_dir).map_err(|error| book_error(&audio_dir, error))?;
    remove_orphan_wavs(book, &audio_dir)?;
    write_file(&staging.path().join("source.txt"), source.as_bytes())?;
    let manifest_path = staging.path().join("book.json");
    let manifest =
        serde_json::to_vec_pretty(book).map_err(|error| book_error(&manifest_path, error))?;
    write_file(&manifest_path, &manifest)?;
    load_book_unrecovered(staging.path())?;
    book_recovery::replace_folder(staging, &target, |folder| {
        load_book_unrecovered(folder).map(|_| ())
    })
}

/// Save may only replace this same book (same source text), never another saved book that
/// happens to have the same name (every paste is called "Pasted Text"), and never a folder
/// that is not a book (Rule 11).
fn ensure_same_book(book: &Book, target: &Path) -> Result<()> {
    #[derive(serde::Deserialize)]
    struct Identity {
        source_sha256: String,
    }
    let manifest = target.join("book.json");
    if !exists(&manifest)? {
        let mut entries = fs::read_dir(target).map_err(|error| book_error(target, error))?;
        return match entries.next() {
            None => Ok(()),
            Some(_) => Err(book_error(
                target,
                "this folder exists and is not a saved book; change the Book Name, then save again",
            )),
        };
    }
    let bytes = read_regular_file(&manifest)?;
    let saved: Identity =
        serde_json::from_slice(&bytes).map_err(|error| book_error(&manifest, error))?;
    if saved.source_sha256 == book.source_sha256 {
        Ok(())
    } else {
        Err(book_error(
            target,
            format!(
                "a different book named '{}' is already saved; change the Book Name, then save again",
                book.name
            ),
        ))
    }
}

fn validate_audio_files(book: &Book, folder: &Path) -> Result<()> {
    let audio_dir = folder.join("audio");
    ensure_real_directory(&audio_dir)?;
    for line in &book.lines {
        let Some(audio) = &line.audio else {
            continue;
        };
        let path = folder.join(audio);
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.file_type().is_file() => {}
            Ok(_) => return Err(book_error(&path, "referenced audio is not a regular file")),
            Err(error)
                if error.kind() == io::ErrorKind::NotFound
                    && matches!(line.status, LineStatus::Stale | LineStatus::None) => {}
            Err(error) => return Err(book_error(&path, error)),
        }
    }
    Ok(())
}

fn remove_orphan_wavs(book: &Book, audio_dir: &Path) -> Result<()> {
    let referenced: std::collections::HashSet<_> = book
        .lines
        .iter()
        .filter_map(|line| line.audio.as_deref())
        .map(str::to_owned)
        .collect();
    let entries = fs::read_dir(audio_dir).map_err(|error| book_error(audio_dir, error))?;
    for entry in entries {
        let entry = entry.map_err(|error| book_error(audio_dir, error))?;
        let path = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|error| book_error(&path, error))?;
        if !file_type.is_file()
            || !path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("wav"))
        {
            continue;
        }
        let relative = format!("audio/{}", entry.file_name().to_string_lossy());
        if !referenced.contains(&relative) {
            fs::remove_file(&path).map_err(|error| book_error(&path, error))?;
        }
    }
    Ok(())
}

fn validate_tree(folder: &Path) -> Result<()> {
    let entries = fs::read_dir(folder).map_err(|error| book_error(folder, error))?;
    for entry in entries {
        let entry = entry.map_err(|error| book_error(folder, error))?;
        let path = entry.path();
        let metadata = fs::symlink_metadata(&path).map_err(|error| book_error(&path, error))?;
        if metadata.file_type().is_dir() {
            validate_tree(&path)?;
        } else if !metadata.file_type().is_file() {
            return Err(book_error(
                &path,
                "book folders cannot contain links or special files",
            ));
        }
    }
    Ok(())
}

/// The book as Save writes it. A line made since then has no sound in the saved book; a sound
/// that an earlier version of the program saved there stays, marked stale once it was made again.
fn without_new_audio(book: &Book, working_folder: &Path, target: &Path) -> Result<Book> {
    let old = if exists(target)? {
        Some(load_book_unrecovered(target)?.0)
    } else {
        None
    };
    let mut saved = book.clone();
    for line in &mut saved.lines {
        let Some(audio) = line.audio.clone() else {
            continue;
        };
        let kept = old
            .iter()
            .flat_map(|old| &old.lines)
            .find(|old| old.id == line.id && old.audio.is_some())
            .filter(|_| target.join(&audio).is_file());
        match kept {
            Some(_) if same_bytes(&working_folder.join(&audio), &target.join(&audio)) => {}
            Some(kept) => {
                line.status = LineStatus::Stale;
                line.audio_narrator.clone_from(&kept.audio_narrator);
                line.audio_engine.clone_from(&kept.audio_engine);
                line.duration = kept.duration;
            }
            None => {
                if line.status != LineStatus::Failed {
                    line.status = LineStatus::None;
                }
                line.audio = None;
                line.audio_narrator = None;
                line.audio_engine = None;
                line.duration = None;
            }
        }
    }
    Ok(saved)
}

fn same_bytes(left: &Path, right: &Path) -> bool {
    let size = |path: &Path| fs::metadata(path).map(|m| m.len()).ok();
    size(left).is_some()
        && size(left) == size(right)
        && matches!((fs::read(left), fs::read(right)), (Ok(l), Ok(r)) if l == r)
}

fn copy_tree_contents(source: &Path, destination: &Path) -> Result<()> {
    copy_tree_except(source, destination, None)
}

fn copy_tree_except(source: &Path, destination: &Path, except: Option<&Path>) -> Result<()> {
    let entries = fs::read_dir(source).map_err(|error| book_error(source, error))?;
    for entry in entries {
        let entry = entry.map_err(|error| book_error(source, error))?;
        let from = entry.path();
        if except == Some(from.as_path()) {
            continue;
        }
        let to = destination.join(entry.file_name());
        let metadata = fs::symlink_metadata(&from).map_err(|error| book_error(&from, error))?;
        if metadata.file_type().is_dir() {
            match fs::symlink_metadata(&to) {
                Ok(existing) if existing.file_type().is_dir() => {}
                Ok(_) => return Err(book_error(&to, "cannot replace a file with a folder")),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    fs::create_dir(&to).map_err(|error| book_error(&to, error))?;
                }
                Err(error) => return Err(book_error(&to, error)),
            }
            copy_tree_contents(&from, &to)?;
        } else if metadata.file_type().is_file() {
            match fs::symlink_metadata(&to) {
                Ok(existing) if !existing.file_type().is_file() => {
                    return Err(book_error(&to, "cannot replace a folder with a file"));
                }
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(book_error(&to, error)),
            }
            fs::copy(&from, &to).map_err(|error| book_error(&to, error))?;
        } else {
            return Err(book_error(
                &from,
                "book folders cannot contain links or special files",
            ));
        }
    }
    Ok(())
}

fn read_regular_file(path: &Path) -> Result<Vec<u8>> {
    let metadata = fs::symlink_metadata(path).map_err(|error| book_error(path, error))?;
    if !metadata.file_type().is_file() {
        return Err(book_error(path, "expected a regular book file"));
    }
    fs::read(path).map_err(|error| book_error(path, error))
}

fn write_file(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)
        .map_err(|error| book_error(path, error))?;
    file.write_all(bytes)
        .and_then(|()| file.sync_all())
        .map_err(|error| book_error(path, error))
}

fn ensure_real_directory(path: &Path) -> Result<()> {
    let metadata = fs::symlink_metadata(path).map_err(|error| book_error(path, error))?;
    if !metadata.file_type().is_dir() {
        return Err(book_error(path, "expected a regular book folder"));
    }
    Ok(())
}

fn exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(book_error(path, error)),
    }
}

fn resolved_target(path: &Path, create_parent: bool) -> Result<PathBuf> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|error| book_error(path, error))?
            .join(path)
    };
    let name = absolute
        .file_name()
        .ok_or_else(|| book_error(path, "target must be a book folder"))?;
    let parent = absolute
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or_else(|| book_error(path, "target folder has no parent"))?;
    if create_parent {
        fs::create_dir_all(parent).map_err(|error| book_error(parent, error))?;
    }
    let canonical_parent = fs::canonicalize(parent).map_err(|error| book_error(parent, error))?;
    let target = canonical_parent.join(name);
    match fs::symlink_metadata(&target) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            Err(book_error(&target, "cannot save through a folder link"))
        }
        Ok(metadata) if metadata.file_type().is_dir() => {
            fs::canonicalize(&target).map_err(|error| book_error(&target, error))
        }
        Ok(_) => Err(book_error(&target, "target must be a book folder")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(target),
        Err(error) => Err(book_error(&target, error)),
    }
}

fn tempdir_in(parent: &Path, prefix: &str) -> Result<TempDir> {
    Builder::new()
        .prefix(prefix)
        .tempdir_in(parent)
        .map_err(|error| book_error(parent, error))
}
