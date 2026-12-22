#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use super::{Cancel, HashCache};

    #[test]
    fn lookup_reuses_hash_for_unchanged_file() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("weights.bin");
        fs::write(&file, b"some model bytes").unwrap();
        let mut cache = HashCache::default();
        let mut calls = 0;
        let first = cache
            .hash_file_with(&file, &mut |path: &Path| {
                calls += 1;
                crate::download::hash_file(path)
            })
            .unwrap();
        let second = cache
            .hash_file_with(&file, &mut |path: &Path| {
                calls += 1;
                crate::download::hash_file(path)
            })
            .unwrap();

        assert_eq!(first, second);
        assert_eq!(calls, 1);
    }

    #[test]
    fn cache_round_trips_through_tsv() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("model.bin");
        fs::write(&file, b"weights").unwrap();
        let cache_path = temp.path().join("model_hashes.tsv");
        let mut cache = HashCache::default();
        let expected = cache.hash_file(&file, &Cancel::new()).unwrap();
        cache.save(&cache_path).unwrap();

        let mut loaded = HashCache::load(&cache_path).unwrap();
        assert_eq!(loaded.hash_file(&file, &Cancel::new()).unwrap(), expected);
        loaded.save(&cache_path).unwrap();
    }
}
// Persistent metadata for hashes computed while looking for installed models.

use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use crate::download::Cancel;

#[derive(Clone, Debug)]
struct CachedHash {
    size: u64,
    modified_ns: i128,
    sha256: String,
}

/// Cached SHA-256 values, keyed by path, size and modification time.
#[derive(Clone, Debug, Default)]
pub struct HashCache {
    files: HashMap<PathBuf, CachedHash>,
}

impl HashCache {
    /// Loads `<data>/model_hashes.tsv`. A missing cache starts empty; malformed rows are skipped.
    pub fn load(path: &Path) -> io::Result<Self> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error),
        };
        let mut cache = Self::default();
        for line in text.lines() {
            let mut fields = line.splitn(4, '\t');
            let (Some(path), Some(size), Some(modified_ns), Some(sha256)) =
                (fields.next(), fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            let (Ok(size), Ok(modified_ns)) = (size.parse(), modified_ns.parse()) else {
                continue;
            };
            if sha256.len() != 64 || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                continue;
            }
            cache.files.insert(
                PathBuf::from(path),
                CachedHash {
                    size,
                    modified_ns,
                    sha256: sha256.to_ascii_lowercase(),
                },
            );
        }
        Ok(cache)
    }

    /// Saves a sorted TSV through a same-directory temporary file and rename.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent)?;
        }
        let mut temporary_name = path.file_name().unwrap_or_default().to_os_string();
        temporary_name.push(format!(".tmp-{}", std::process::id()));
        let temporary = path.with_file_name(temporary_name);
        let mut rows: Vec<_> = self.files.iter().collect();
        rows.sort_by(|(left, _), (right, _)| left.to_string_lossy().cmp(&right.to_string_lossy()));

        let result = (|| {
            let mut output = File::create(&temporary)?;
            for (file, cached) in rows {
                writeln!(
                    output,
                    "{}\t{}\t{}\t{}",
                    file.to_string_lossy(),
                    cached.size,
                    cached.modified_ns,
                    cached.sha256
                )?;
            }
            output.sync_all()?;
            drop(output);
            fs::rename(&temporary, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result
    }

    /// Returns the file hash, reading it only when its size or modification time changed.
    /// `cancel` stops the reading with an error.
    pub fn hash_file(&mut self, path: &Path, cancel: &Cancel) -> io::Result<String> {
        self.hash_file_with(path, &mut |path: &Path| {
            crate::download::hash_file_until(path, cancel).map_err(io::Error::other)
        })
    }

    fn hash_file_with<F>(&mut self, path: &Path, hash: &mut F) -> io::Result<String>
    where
        F: FnMut(&Path) -> io::Result<String>,
    {
        let before = fs::metadata(path)?;
        let size = before.len();
        let mtime_ns = modified_ns(&before)?;
        if let Some(cached) = self.files.get(path)
            && cached.size == size
            && cached.modified_ns == mtime_ns
        {
            return Ok(cached.sha256.clone());
        }

        let sha256 = hash(path)?;
        let after = fs::metadata(path)?;
        if after.len() == size && modified_ns(&after)? == mtime_ns {
            self.files.insert(
                path.to_path_buf(),
                CachedHash {
                    size,
                    modified_ns: mtime_ns,
                    sha256: sha256.clone(),
                },
            );
        }
        Ok(sha256)
    }
}

fn modified_ns(metadata: &fs::Metadata) -> io::Result<i128> {
    let modified = metadata.modified()?;
    Ok(match modified.duration_since(UNIX_EPOCH) {
        Ok(duration) => duration.as_nanos() as i128,
        Err(error) => -(error.duration().as_nanos() as i128),
    })
}
