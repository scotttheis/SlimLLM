//! The Hugging Face token for gated speech models. The one shared token lives in
//! `slimllm_core::hf`; these are thin wrappers so Audio's callers stay as they are.

use std::path::{Path, PathBuf};

use crate::error::AudioError;

#[must_use]
pub fn path(data_dir: &Path) -> PathBuf {
    slimllm_core::hf::path(data_dir)
}

/// Saves a token the user typed in. Whitespace around it is dropped; one inside is refused.
pub fn save(data_dir: &Path, token: &str) -> Result<(), AudioError> {
    Ok(slimllm_core::hf::save(data_dir, token)?)
}

/// The saved token, if there is one.
#[must_use]
pub fn load(data_dir: &Path) -> Option<String> {
    slimllm_core::hf::load(data_dir)
}

/// Deletes the saved token. Returns whether one existed.
pub fn forget(data_dir: &Path) -> Result<bool, AudioError> {
    Ok(slimllm_core::hf::forget(data_dir)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_load_and_forget() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(load(tmp.path()), None);
        save(tmp.path(), "  hf_abcdefgh123  ").unwrap();
        assert_eq!(load(tmp.path()).as_deref(), Some("hf_abcdefgh123"));
        assert!(forget(tmp.path()).unwrap());
        assert!(!forget(tmp.path()).unwrap());
        assert_eq!(load(tmp.path()), None);
    }

    #[test]
    fn junk_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(save(tmp.path(), "short").is_err());
        assert!(save(tmp.path(), "hf_has a space").is_err());
        assert!(!path(tmp.path()).exists());
    }
}
