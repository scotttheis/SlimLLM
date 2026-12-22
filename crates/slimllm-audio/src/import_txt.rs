//! Decoding for small text files imported by Audio.

use std::path::Path;

use crate::error::{AudioError, Result};

/// Decode BOM-marked UTF-16, UTF-8, or Windows-1252 text without failing.
#[must_use]
pub fn decode_text(bytes: &[u8]) -> String {
    if let Some(rest) = bytes.strip_prefix(&[0xff, 0xfe]) {
        return decode_utf16(rest, true);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xfe, 0xff]) {
        return decode_utf16(rest, false);
    }

    let bytes = match bytes.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        Some(rest) => rest,
        None => bytes,
    };
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => encoding_rs::WINDOWS_1252
            .decode_without_bom_handling(bytes)
            .0
            .into_owned(),
    }
}

fn decode_utf16(bytes: &[u8], little_endian: bool) -> String {
    let (pairs, trailing_bytes) = bytes.as_chunks::<2>();
    let mut decoded: String = std::char::decode_utf16(pairs.iter().map(|pair| {
        if little_endian {
            u16::from_le_bytes(*pair)
        } else {
            u16::from_be_bytes(*pair)
        }
    }))
    .map(|character| match character {
        Ok(character) => character,
        Err(_) => '\u{fffd}',
    })
    .collect();
    if !trailing_bytes.is_empty() {
        decoded.push('\u{fffd}');
    }
    decoded
}

/// Read a text file, retaining its path and the underlying reason on failure.
pub fn read_text_file(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path).map_err(|error| AudioError::Import {
        path: path.to_path_buf(),
        reason: error.to_string(),
    })?;
    Ok(decode_text(&bytes))
}
