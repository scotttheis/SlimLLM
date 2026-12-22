//! Selects files from the pinned macOS llama.cpp archive.

use std::fs::{self, File};
use std::io;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Component, Path};

use flate2::read::GzDecoder;

use crate::download::DownloadError;

/// Flatten the archive like the zip installer. Library aliases must point to another
/// library by name in the same directory, and are created after all the regular files.
pub(super) fn unpack(
    archive: &Path,
    into: &Path,
    wanted: &dyn Fn(&str) -> bool,
    files: &mut Vec<String>,
) -> Result<(), DownloadError> {
    let mut tar = tar::Archive::new(GzDecoder::new(File::open(archive)?));
    let mut aliases = Vec::new();
    for entry in tar.entries()? {
        let mut entry = entry?;
        let path = entry.path()?;
        if !path
            .components()
            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
        {
            continue;
        }
        let Some(name) = path
            .file_name()
            .and_then(|name| name.to_str())
            .filter(|name| wanted(name))
        else {
            continue;
        };
        let name = name.to_owned();
        let kind = entry.header().entry_type();
        if kind.is_file() {
            let mode = entry.header().mode()? & 0o755;
            let dest = into.join(&name);
            io::copy(&mut entry, &mut File::create(&dest)?)?;
            fs::set_permissions(&dest, fs::Permissions::from_mode(mode))?;
            files.push(name);
        } else if kind.is_symlink() && name.ends_with(".dylib") {
            let target = entry.link_name()?;
            let local_library = target
                .as_deref()
                .and_then(Path::to_str)
                .filter(|name| name.ends_with(".dylib") && wanted(name))
                .filter(|name| !name.contains(['/', '\\', ':']));
            let Some(target) = local_library else {
                return Err(DownloadError::Failed(format!(
                    "invalid library link {name}"
                )));
            };
            aliases.push((name, target.to_owned()));
        }
    }
    for (name, target) in &aliases {
        symlink(target, into.join(name))?;
    }
    for (name, _) in aliases {
        if !into.join(&name).is_file() {
            return Err(DownloadError::Failed(format!(
                "missing target for library link {name}"
            )));
        }
        files.push(name);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::setup::engine::{self, STAMP, wanted_file};

    fn make_archive(path: &Path, target: &str) {
        let file = File::create(path).unwrap();
        let gzip = flate2::write::GzEncoder::new(file, flate2::Compression::fast());
        let mut tar = tar::Builder::new(gzip);
        let mut link = tar::Header::new_gnu();
        link.set_entry_type(tar::EntryType::Symlink);
        link.set_mode(0o777);
        link.set_size(0);
        tar.append_link(&mut link, "release/libllama.0.dylib", target)
            .unwrap();
        for (name, mode) in [
            ("release/llama-server", 0o755),
            ("release/libllama.0.8.dylib", 0o644),
            ("release/libllama-cli-impl.dylib", 0o644),
            ("release/libllama-server-impl.dylib", 0o644),
        ] {
            let mut header = tar::Header::new_gnu();
            header.set_mode(mode);
            header.set_size(4);
            tar.append_data(&mut header, name, &b"test"[..]).unwrap();
        }
        tar.into_inner().unwrap().finish().unwrap();
    }

    #[test]
    fn keeps_the_server_and_working_library_aliases() {
        let scratch = tempfile::tempdir().unwrap();
        let archive = scratch.path().join("release.tar.gz");
        let install = scratch.path().join("install");
        make_archive(&archive, "libllama.0.8.dylib");
        let server =
            engine::unpack(&[archive], &install, "test", "llama-server", wanted_file).unwrap();
        assert_eq!(
            server.metadata().unwrap().permissions().mode() & 0o777,
            0o755
        );
        assert_eq!(fs::read(install.join("libllama.0.dylib")).unwrap(), b"test");
        assert!(install.join("libllama-server-impl.dylib").is_file());
        assert!(!install.join("libllama-cli-impl.dylib").exists());
        assert!(install.join(STAMP).is_file());
    }

    #[test]
    fn refuses_library_links_outside_the_install() {
        let scratch = tempfile::tempdir().unwrap();
        let archive = scratch.path().join("release.tar.gz");
        let install = scratch.path().join("install");
        make_archive(&archive, "../libllama.0.8.dylib");
        let result = engine::unpack(&[archive], &install, "test", "llama-server", wanted_file);
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("invalid library link")
        );
        assert!(!install.exists());
        assert!(!scratch.path().join("install.tmp").exists());
    }
}
