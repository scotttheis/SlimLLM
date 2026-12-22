//! SlimLLM's own secret files: the API key file, the saved Hugging Face and Tavily tokens and
//! the config file (it may hold `[client] key`). Tools that read or write a path someone
//! else names (MCP tools, indexing) refuse them, so a caller can never get a secret back or
//! write over one (the project plan 14.3, docs/MCP_EVAL.md).

use std::path::{Path, PathBuf};

/// `<data_dir>/api_keys.txt` (also `AppPaths::api_key_file`).
pub const API_KEY_FILE: &str = "api_keys.txt";
/// `<data_dir>/hf_token.txt`, saved by Audio when the user types a token in.
pub const HF_TOKEN_FILE: &str = "hf_token.txt";
/// `<data_dir>/tavily_key.txt`, the optional Internet search key.
pub const TAVILY_KEY_FILE: &str = "tavily_key.txt";

pub struct SecretFiles(Vec<PathBuf>);

impl SecretFiles {
    /// The secret files in `data_dir`, plus the config file when there is one.
    #[must_use]
    pub fn new(data_dir: &Path, config_file: Option<&Path>) -> Self {
        let mut files: Vec<PathBuf> = [API_KEY_FILE, HF_TOKEN_FILE, TAVILY_KEY_FILE]
            .iter()
            .map(|name| data_dir.join(name))
            .collect();
        files.extend(config_file.map(Path::to_path_buf));
        Self(files.iter().filter_map(|file| normalize(file)).collect())
    }

    /// True when `path` is (or, for a file not made yet, would be) one of the secret files,
    /// however it is spelled: relative parts, `..`, links and, on Windows, letter case.
    #[must_use]
    pub fn contains(&self, path: &Path) -> bool {
        normalize(path).is_some_and(|path| self.0.contains(&path))
    }

    /// An error naming the file when `path` is a secret file.
    pub fn refuse(&self, path: &Path) -> Result<(), String> {
        if self.contains(path) {
            return Err(format!(
                "'{}' is one of SlimLLM's own secret files (API keys, tokens or the config); \
                 tools never read or write it.",
                path.display()
            ));
        }
        Ok(())
    }
}

/// The real path of a file, or of its folder plus its name when the file does not exist.
/// `None` when not even the folder exists (then it is not a secret file either).
fn normalize(path: &Path) -> Option<PathBuf> {
    let real = std::fs::canonicalize(path).ok().or_else(|| {
        let name = path.file_name()?;
        let parent = path.parent().filter(|p| !p.as_os_str().is_empty())?;
        Some(std::fs::canonicalize(parent).ok()?.join(name))
    })?;
    if cfg!(windows) {
        // Windows file names ignore case: API_KEYS.TXT is the same file.
        Some(PathBuf::from(real.to_string_lossy().to_lowercase()))
    } else {
        Some(real)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_secret_files_however_they_are_spelled() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data");
        std::fs::create_dir_all(data.join("sub")).unwrap();
        std::fs::write(data.join(API_KEY_FILE), "sl-key").unwrap();
        let config = tmp.path().join("slimllm.toml");
        std::fs::write(&config, "").unwrap();
        let secrets = SecretFiles::new(&data, Some(&config));

        assert!(secrets.contains(&data.join(API_KEY_FILE)));
        assert!(secrets.contains(&data.join("sub").join("..").join(API_KEY_FILE)));
        assert!(secrets.contains(&config));
        // Not saved yet, but still never to be written by a tool.
        assert!(secrets.contains(&data.join(HF_TOKEN_FILE)));
        assert!(secrets.refuse(&data.join(TAVILY_KEY_FILE)).is_err());
        if cfg!(windows) {
            assert!(secrets.contains(&data.join("API_KEYS.TXT")));
        }
        assert!(!secrets.contains(&data.join("notes.txt")));
        assert!(!secrets.contains(&tmp.path().join("missing").join(API_KEY_FILE)));
        assert!(secrets.refuse(&data.join("notes.txt")).is_ok());
    }
}
