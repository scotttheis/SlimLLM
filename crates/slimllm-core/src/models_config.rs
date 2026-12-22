//! User-added folders that the installed-model scanner should include.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// Additional places to inspect for installed models.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct ModelsConfig {
    pub extra_folders: Vec<PathBuf>,
}

/// Adds a folder to `[models].extra_folders`, preserving other settings and the first original.
pub fn add_extra_folder(config_path: &Path, folder: &Path) -> Result<()> {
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
    let models = table
        .entry("models")
        .or_insert_with(|| toml::Value::Table(toml::Table::new()));
    let models = models
        .as_table_mut()
        .ok_or_else(|| Error::Message("configuration [models] must be a table".into()))?;
    let folders = models
        .entry("extra_folders")
        .or_insert_with(|| toml::Value::Array(Vec::new()));
    let folders = folders.as_array_mut().ok_or_else(|| {
        Error::Message("configuration models.extra_folders must be a list".into())
    })?;
    let value = toml::Value::try_from(folder)
        .map_err(|error| Error::Message(format!("cannot write the model folder: {error}")))?;
    if !folders.contains(&value) {
        folders.push(value);
    }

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
