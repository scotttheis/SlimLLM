//! API keys in llama-server's `--api-key-file` (one key per line, `#` lines are comments;
//! both verified against b12069, see `docs/ENVIRONMENT.md`).
//!
//! SlimLLM writes each key as two lines: `# <name> <date>` followed by the key. Lines it did
//! not write (hand-added keys or comments) are kept as they are.

use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::Path;

use sha2::{Digest, Sha256};

use crate::{Error, Result};

/// Every SlimLLM key starts with this, so it is easy to recognise in a config or a log.
pub const KEY_PREFIX: &str = "sl-";
const KEY_BYTES: usize = 32;

/// A named key as `slimllm token list` shows it: never the key itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyInfo {
    pub name: String,
    pub date: String,
}

/// What [`list_keys`] found in the key file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KeyListing {
    pub named: Vec<KeyInfo>,
    /// Keys without a `# <name> <date>` line above them (added by hand).
    pub unnamed: usize,
}

/// The identity of a presented API key, without returning or logging its secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyAuthorization {
    /// `None` for hand-added keys without a `# <name> <date>` header.
    pub name: Option<String>,
    /// Stable, one-way identity used to bind remote MCP sessions to the key that opened them.
    pub fingerprint: String,
}

/// A new key: `sl-` plus 32 random bytes as hex.
#[must_use]
pub fn generate_key() -> String {
    let mut bytes = [0u8; KEY_BYTES];
    // ThreadRng is a cryptographically secure generator seeded from the OS.
    rand::fill(&mut bytes[..]);
    format!("{KEY_PREFIX}{}", hex::encode(bytes))
}

/// Today's local date as `YYYY-MM-DD`; UTC when the local time zone cannot be read (the
/// `time` crate refuses on Unix while other threads run, so call this early).
#[must_use]
pub fn today() -> String {
    time::OffsetDateTime::now_local()
        .unwrap_or_else(|_| time::OffsetDateTime::now_utc())
        .date()
        .to_string()
}

/// Names become one word in a `#` line, so they must be simple and unique.
pub fn validate_name(name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if ok {
        Ok(())
    } else {
        Err(Error::Message(format!(
            "invalid key name '{name}': use 1 to 64 letters, digits, '-', '_' or '.'"
        )))
    }
}

/// One line of the key file, classified.
enum Line {
    /// `# <name> <date>` directly followed by a key line.
    Header(KeyInfo),
    Key,
    Other,
}

fn is_key_line(line: &str) -> bool {
    let line = line.trim();
    !line.is_empty() && !line.starts_with('#')
}

fn parse_header(line: &str) -> Option<KeyInfo> {
    let rest = line.trim().strip_prefix('#')?;
    let mut words = rest.split_whitespace();
    let (name, date) = (words.next()?, words.next()?);
    (words.next().is_none() && validate_name(name).is_ok()).then(|| KeyInfo {
        name: name.to_owned(),
        date: date.to_owned(),
    })
}

fn classify(text: &str) -> Vec<Line> {
    let lines: Vec<&str> = text.lines().collect();
    lines
        .iter()
        .enumerate()
        .map(|(i, line)| match parse_header(line) {
            Some(info) if lines.get(i + 1).is_some_and(|next| is_key_line(next)) => {
                Line::Header(info)
            }
            _ if is_key_line(line) => Line::Key,
            _ => Line::Other,
        })
        .collect()
}

fn read_key_file(path: &Path) -> Result<String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(Error::Message(format!(
            "cannot read key file '{}': {error}",
            path.display()
        ))),
    }
}

/// Authenticates a key against the current key file. Returning only its name and a one-way
/// fingerprint lets remote services apply named grants and bind MCP sessions without
/// retaining the credential. Re-reading the file makes revocation effective immediately.
pub fn authenticate_key(path: &Path, presented: &str) -> Result<Option<KeyAuthorization>> {
    let text = read_key_file(path)?;
    let lines: Vec<&str> = text.lines().collect();
    // Digests are compared, not the keys: a plain string compare stops at the first wrong
    // character, and that timing could tell a network caller how much of a key is right.
    let wanted = Sha256::digest(presented.as_bytes());
    for (index, raw) in lines.iter().enumerate() {
        let key = raw.trim();
        if !is_key_line(key) {
            continue;
        }
        let digest = Sha256::digest(key.as_bytes());
        if digest != wanted {
            continue;
        }
        let name = index
            .checked_sub(1)
            .and_then(|previous| parse_header(lines[previous]))
            .map(|header| header.name);
        let fingerprint = hex::encode(digest);
        return Ok(Some(KeyAuthorization { name, fingerprint }));
    }
    Ok(None)
}

/// Whether `presented` is `key`, in time that does not depend on how much of it is right.
#[must_use]
pub fn same_key(key: &str, presented: &str) -> bool {
    Sha256::digest(key.as_bytes()) == Sha256::digest(presented.as_bytes())
}

/// Lists the keys in `path` (a missing file has none).
pub fn list_keys(path: &Path) -> Result<KeyListing> {
    let text = read_key_file(path)?;
    let mut listing = KeyListing::default();
    let mut after_header = false;
    for line in classify(&text) {
        match line {
            Line::Header(info) => {
                listing.named.push(info);
                after_header = true;
                continue;
            }
            Line::Key if !after_header => listing.unnamed += 1,
            Line::Key | Line::Other => {}
        }
        after_header = false;
    }
    Ok(listing)
}

/// Creates a key named `name`, appends it to `path` and returns it. Refuses a name that
/// already exists.
pub fn create_key(path: &Path, name: &str, date: &str) -> Result<String> {
    validate_name(name)?;
    let text = read_key_file(path)?;
    if list_keys(path)?.named.iter().any(|key| key.name == name) {
        return Err(Error::Message(format!(
            "a key named '{name}' already exists; revoke it first or choose another name"
        )));
    }
    let key = generate_key();
    let separator = if text.is_empty() || text.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    if let Some(dir) = path.parent() {
        crate::paths::ensure_dir(dir)?;
    }
    let mut file = open_private(OpenOptions::new().create(true).append(true), path)?;
    write!(file, "{separator}# {name} {date}\n{key}\n")
        .and_then(|()| file.sync_all())
        .map_err(|error| write_error(path, &error))?;
    restrict_to_owner(path)?;
    Ok(key)
}

/// Removes the key named `name` (its `#` line and key line). Returns how many entries were
/// removed; an unknown name is an error.
pub fn revoke_key(path: &Path, name: &str) -> Result<usize> {
    let text = read_key_file(path)?;
    let mut kept = String::with_capacity(text.len());
    let mut removed = 0;
    let mut skip_next_key = false;
    for (line, raw) in classify(&text).into_iter().zip(text.lines()) {
        match line {
            Line::Header(info) if info.name == name => {
                removed += 1;
                skip_next_key = true;
                continue;
            }
            Line::Key if skip_next_key => {
                skip_next_key = false;
                continue;
            }
            _ => {}
        }
        skip_next_key = false;
        kept.push_str(raw);
        kept.push('\n');
    }
    if removed == 0 {
        return Err(Error::Message(format!(
            "no key named '{name}' in '{}'; see `slimllm token list`",
            path.display()
        )));
    }
    write_private_atomic(path, &kept)?;
    Ok(removed)
}

/// Writes a secret (an API key file, a Hugging Face token) readable only by this user:
/// mode 0600 on Unix; on Windows the file sits in the user's own data folder.
pub fn write_private_file(path: &Path, text: &str) -> Result<()> {
    write_private_atomic(path, text)
}

/// Replaces `path` with `text` (temp file in the same folder, then rename), so a crash
/// never leaves a half-written key file.
fn write_private_atomic(path: &Path, text: &str) -> Result<()> {
    let tmp = path.with_extension("txt.tmp");
    let mut file = open_private(
        OpenOptions::new().create(true).write(true).truncate(true),
        &tmp,
    )?;
    file.write_all(text.as_bytes())
        .and_then(|()| file.sync_all())
        .map_err(|error| write_error(&tmp, &error))?;
    drop(file);
    restrict_to_owner(&tmp)?;
    fs::rename(&tmp, path).map_err(|error| write_error(path, &error))
}

/// Opens with mode 0600 on Unix when the file is created. On Windows the file inherits the
/// data folder's permissions, which sit in the user's own profile.
fn open_private(options: &mut OpenOptions, path: &Path) -> Result<fs::File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    options
        .open(path)
        .map_err(|error| write_error(path, &error))
}

/// Unix: also tightens a file that already existed with wider permissions.
fn restrict_to_owner(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
            .map_err(|error| write_error(path, &error))?;
    }
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn write_error(path: &Path, error: &std::io::Error) -> Error {
    Error::Message(format!(
        "cannot write key file '{}': {error}",
        path.display()
    ))
}

#[cfg(test)]
#[path = "keys_tests.rs"]
mod tests;
