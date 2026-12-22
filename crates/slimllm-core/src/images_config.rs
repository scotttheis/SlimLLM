//! `[images]` settings for the Images tool (the image design notes).

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// `[images]`: unknown keys are errors, like everywhere else in the config.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct ImagesConfig {
    /// Turns the Images tool off.
    pub enabled: bool,
    /// Folder of image models; `None` means [`default_models_dir`].
    pub models_dir: Option<PathBuf>,
    /// Image engine program; `None` means the one shipped with the app.
    pub engine: Option<PathBuf>,
}

impl Default for ImagesConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            models_dir: None,
            engine: None,
        }
    }
}

impl ImagesConfig {
    /// Image models folder: the config value, else [`default_models_dir`].
    #[must_use]
    pub fn models_dir(&self, chat_models_dir: &Path, install_dir: &Path) -> PathBuf {
        self.models_dir
            .clone()
            .unwrap_or_else(|| default_models_dir(chat_models_dir, install_dir))
    }
}

/// `<chat models folder>/Image`; on macOS `<install folder>/image-models`.
#[must_use]
pub fn default_models_dir(chat_models_dir: &Path, install_dir: &Path) -> PathBuf {
    if cfg!(target_os = "macos") {
        install_dir.join("image-models")
    } else {
        chat_models_dir.join("Image")
    }
}

/// Records `folder` as `[images] models_dir` so later versions keep using it. A folder already
/// there is left alone. The first rewrite keeps the original file next to it, as for profiles.
pub fn remember_models_dir(config_path: &Path, folder: &Path) -> Result<()> {
    write_folder(config_path, "images", "models_dir", folder, false)
}

/// Writes one folder setting into the configuration file, keeping everything else. With
/// `replace` off a folder already set is left alone.
pub(crate) fn write_folder(
    config_path: &Path,
    section: &str,
    key: &str,
    folder: &Path,
    replace: bool,
) -> Result<()> {
    let text = match fs::read_to_string(config_path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(source) => {
            return Err(Error::Message(format!(
                "cannot read configuration '{}': {source}",
                config_path.display()
            )));
        }
    };
    let mut table: toml::Table = toml::from_str(&text)
        .map_err(|error| Error::Message(format!("invalid configuration TOML: {error}")))?;
    table
        .entry("config_version")
        .or_insert(toml::Value::Integer(
            crate::config::Config::default().config_version,
        ));
    let settings = table
        .entry(section)
        .or_insert_with(|| toml::Value::Table(toml::Table::new()))
        .as_table_mut()
        .ok_or_else(|| Error::Message(format!("configuration [{section}] must be a table")))?;
    if !replace && settings.contains_key(key) {
        return Ok(());
    }
    let value = toml::Value::try_from(folder)
        .map_err(|error| Error::Message(format!("cannot write the folder: {error}")))?;
    settings.insert(key.into(), value);
    if let Some(parent) = config_path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    let output = toml::to_string_pretty(&table)
        .map_err(|error| Error::Message(format!("cannot write the config: {error}")))?;
    let backup = config_path.with_extension("toml.orig");
    if !text.is_empty() && !backup.exists() {
        fs::write(&backup, &text)?;
    }
    fs::write(config_path, output)?;
    Ok(())
}

#[cfg(test)]
#[path = "images_config_tests.rs"]
mod tests;
