//! The two small `config.json` files the Voice catalog does not download: they are built into
//! the program (so a download needs no helper script). Git may check them out with Windows line
//! ends, so every `\r` is removed before the size and hash are checked (design 8.11).

use sha2::{Digest, Sha256};

use crate::error::{Result, VoiceError};
use crate::manifest::Manifest;

const FILES: [(&str, &[u8]); 2] = [
    (
        "crates/slimllm-voice/assets/pocket-tts-config.json",
        include_bytes!("../assets/pocket-tts-config.json"),
    ),
    (
        "crates/slimllm-voice/assets/pocket-tts-cloning-config.json",
        include_bytes!("../assets/pocket-tts-cloning-config.json"),
    ),
];

/// The built-in copy of the file the catalog names with `source_in_repo = name`, with line
/// ends fixed and its size and SHA-256 checked against the catalog.
pub fn bundled_file(name: &str) -> Result<Vec<u8>> {
    let Some((_, raw)) = FILES.iter().find(|(n, _)| *n == name) else {
        return Err(VoiceError::Model(format!(
            "no built-in copy of '{name}' in this program"
        )));
    };
    let bytes: Vec<u8> = raw.iter().copied().filter(|b| *b != b'\r').collect();
    let manifest = Manifest::built_in()?;
    let spec = manifest
        .models
        .iter()
        .flat_map(|m| m.files.iter())
        .find(|f| f.source_in_repo == name)
        .ok_or_else(|| VoiceError::Model(format!("'{name}' is not in the Voice model list")))?;
    let found = hex::encode(Sha256::digest(&bytes));
    if bytes.len() as u64 != spec.bytes || found != spec.sha256 {
        return Err(VoiceError::Model(format!(
            "the built-in copy of '{name}' does not match the model list"
        )));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_built_in_files_pass_their_checks_without_carriage_returns() {
        for (name, _) in FILES {
            let bytes = bundled_file(name).unwrap();
            assert!(!bytes.contains(&b'\r'), "{name}");
        }
    }

    #[test]
    fn an_unknown_name_is_refused() {
        assert!(bundled_file("nope.json").is_err());
    }
}
