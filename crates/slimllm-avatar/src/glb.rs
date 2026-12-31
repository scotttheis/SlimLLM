//! The GLB container: a header, a JSON chunk, then a binary chunk.

use crate::{Error, Result};

const JSON: u32 = 0x4E4F_534A;
const BIN: u32 = 0x004E_4942;

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    let four = bytes.get(at..at.checked_add(4)?)?;
    Some(u32::from_le_bytes(four.try_into().ok()?))
}

/// The JSON and binary parts.
pub fn split(bytes: &[u8]) -> Result<(&[u8], &[u8])> {
    if bytes.get(..4) != Some(b"glTF") {
        return Err(Error::new("This is not a VRM character file."));
    }
    if word(bytes, 4) != Some(2) {
        return Err(Error::new(
            "This file uses a format version we cannot read.",
        ));
    }
    let cut = || Error::new("The file is incomplete.");
    let (mut json, mut bin) = (None, None);
    let mut at = 12;
    while at < bytes.len() {
        let length = word(bytes, at).ok_or_else(cut)? as usize;
        let kind = word(bytes, at + 4).ok_or_else(cut)?;
        let end = (at + 8).checked_add(length).ok_or_else(cut)?;
        let data = bytes.get(at + 8..end).ok_or_else(cut)?;
        match kind {
            JSON if json.is_none() => json = Some(data),
            BIN if bin.is_none() => bin = Some(data),
            _ => {}
        }
        at = end;
    }
    Ok((json.ok_or_else(cut)?, bin.unwrap_or_default()))
}
