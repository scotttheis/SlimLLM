//! The one Hugging Face token for every kind of model: saved only when the user types it in, in
//! `<data_dir>/hf_token.txt` readable only by this user, and only after Hugging Face accepted it.
//! "Forget token" deletes it. Never logged, never put in the project, never set as an
//! environment variable.

use std::path::{Path, PathBuf};

use crate::{Error, Result};

const FILE: &str = crate::secret::HF_TOKEN_FILE;
const WHOAMI_URL: &str = "https://huggingface.co/api/whoami-v2";
/// The check must end: the connect dialog waits for it.
const WHOAMI_LIMIT: std::time::Duration = std::time::Duration::from_secs(30);

/// Why Hugging Face could not confirm a token.
#[derive(Debug, thiserror::Error)]
pub enum HfError {
    /// It does not look like a token at all (nothing was sent anywhere).
    #[error(
        "that does not look like a Hugging Face token (copy it from your account's Access Tokens page)"
    )]
    Malformed,
    /// Hugging Face said the token is not valid.
    #[error("Hugging Face did not accept that token; check it and try again")]
    Refused,
    /// Hugging Face could not be reached or answered something unreadable.
    #[error("cannot reach Hugging Face to check the token: {0}")]
    Network(String),
    /// The token was accepted but could not be saved.
    #[error("{0}")]
    Save(#[from] Error),
}

#[must_use]
pub fn path(data_dir: &Path) -> PathBuf {
    data_dir.join(FILE)
}

fn well_formed(token: &str) -> bool {
    token.len() >= 8 && !token.chars().any(char::is_whitespace)
}

/// Saves a token the user typed in. Whitespace around it is dropped; one inside is refused.
/// This does not ask Hugging Face: use [`connect`] for that.
pub fn save(data_dir: &Path, token: &str) -> Result<()> {
    let token = token.trim();
    if !well_formed(token) {
        return Err(Error::Message(HfError::Malformed.to_string()));
    }
    std::fs::create_dir_all(data_dir)?;
    crate::keys::write_private_file(&path(data_dir), &format!("{token}\n"))
}

/// The saved token, if there is one.
#[must_use]
pub fn load(data_dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(path(data_dir)).ok()?;
    let token = text.trim();
    (!token.is_empty()).then(|| token.to_owned())
}

/// Deletes the saved token. Returns whether one existed.
pub fn forget(data_dir: &Path) -> Result<bool> {
    match std::fs::remove_file(path(data_dir)) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e.into()),
    }
}

/// Asks Hugging Face whose token this is; returns the account name.
pub async fn whoami(client: &reqwest::Client, token: &str) -> std::result::Result<String, HfError> {
    whoami_at(client, WHOAMI_URL, token).await
}

async fn whoami_at(
    client: &reqwest::Client,
    url: &str,
    token: &str,
) -> std::result::Result<String, HfError> {
    let response = client
        .get(url)
        .bearer_auth(token)
        .timeout(WHOAMI_LIMIT)
        .send()
        .await
        .map_err(|e| HfError::Network(e.without_url().to_string()))?;
    let status = response.status();
    if status == reqwest::StatusCode::UNAUTHORIZED {
        return Err(HfError::Refused);
    }
    if !status.is_success() {
        return Err(HfError::Network(format!("Hugging Face answered {status}")));
    }
    let body: serde_json::Value = response
        .json()
        .await
        .map_err(|e| HfError::Network(e.without_url().to_string()))?;
    body.get("name")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| HfError::Network("Hugging Face sent an answer without a name".into()))
}

/// Checks the token with Hugging Face and saves it only if it is accepted. Returns the account
/// name.
pub async fn connect(
    data_dir: &Path,
    client: &reqwest::Client,
    token: &str,
) -> std::result::Result<String, HfError> {
    connect_at(data_dir, client, WHOAMI_URL, token).await
}

async fn connect_at(
    data_dir: &Path,
    client: &reqwest::Client,
    url: &str,
    token: &str,
) -> std::result::Result<String, HfError> {
    let token = token.trim();
    if !well_formed(token) {
        return Err(HfError::Malformed);
    }
    let name = whoami_at(client, url, token).await?;
    save(data_dir, token)?;
    Ok(name)
}

#[cfg(test)]
#[path = "hf_tests.rs"]
mod tests;
