use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use directories::BaseDirs;
use serde::{Deserialize, Serialize};

use crate::audio_config::AudioConfig;
use crate::client::ClientConfig;
use crate::images_config::ImagesConfig;
use crate::mcp_config::{
    McpServerConfig, McpServerEntry, validate_entries, validate_game_chat_limits, validate_grants,
};
use crate::voice_config::VoiceConfig;
use crate::{Error, Result};

const SUPPORTED_CONFIG_VERSION: i64 = 1;

/// Profile name that is rendered as the presets INI global `[*]` section.
pub const DEFAULT_PROFILE_NAME: &str = "default";

/// Application configuration loaded from TOML.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub config_version: i64,
    pub paths: PathsConfig,
    pub engine: EngineConfig,
    /// `[models]`: additional folders to scan for installed models.
    pub models: crate::models_config::ModelsConfig,
    /// `[[profile]]` entries, rendered into llama-server's presets INI.
    #[serde(rename = "profile")]
    pub profiles: Vec<ProfileConfig>,
    /// `[client]`: where `slimllm tui` and `slimllm chat` connect.
    pub client: ClientConfig,
    /// `[mcp_server]`: what `slimllm mcp` offers.
    pub mcp_server: McpServerConfig,
    /// `[[mcp]]` entries: MCP servers the chat clients use (task 6.6).
    pub mcp: Vec<McpServerEntry>,
    /// `[audio]`: the Audio tool (Phase 9).
    pub audio: AudioConfig,
    /// `[images]`: the Images tool.
    pub images: ImagesConfig,
    /// `[voice]`: speech in and out (Phase 8).
    pub voice: VoiceConfig,
    /// `[updates]`: where newer versions are looked for.
    pub updates: crate::updates::UpdatesConfig,
}

impl Config {
    /// Loads configuration from the CLI path, `SLIMLLM_CONFIG`, or platform config directory.
    ///
    /// If the platform config file does not exist, built-in defaults are returned.
    pub fn load(cli_path: Option<&Path>) -> Result<Self> {
        let environment_path = std::env::var_os("SLIMLLM_CONFIG");
        let platform_path = platform_config_path();
        let selected_path = resolve_config_path(
            cli_path,
            environment_path.as_deref(),
            platform_path.as_deref(),
        );

        let Some(path) = selected_path else {
            return Ok(Self::default());
        };

        match Self::from_file(&path) {
            Err(Error::ConfigFileRead { source, .. })
                if cli_path.is_none()
                    && environment_path.is_none()
                    && source.kind() == std::io::ErrorKind::NotFound =>
            {
                Ok(Self::default())
            }
            result => result,
        }
    }

    /// Reads and parses a TOML configuration file.
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let contents = fs::read_to_string(path).map_err(|source| Error::ConfigFileRead {
            path: path.to_path_buf(),
            source,
        })?;
        Self::from_toml(&contents)
    }

    /// Parses TOML and rejects configuration versions this build does not support.
    pub fn from_toml(contents: &str) -> Result<Self> {
        let config: Self = toml::from_str(contents)
            .map_err(|error| Error::Message(format!("invalid configuration TOML: {error}")))?;

        if config.config_version != SUPPORTED_CONFIG_VERSION {
            return Err(Error::UnsupportedConfigVersion {
                found: config.config_version,
                supported: SUPPORTED_CONFIG_VERSION,
            });
        }

        config.validate()?;
        Ok(config)
    }

    fn validate(&self) -> Result<()> {
        validate_entries(&self.mcp)?;
        validate_grants(&self.mcp_server.grants)?;
        validate_game_chat_limits(&self.mcp_server)?;
        self.audio.validate()?;
        self.voice.validate()?;
        let mut seen = HashSet::new();
        for profile in &self.profiles {
            let name = profile.name.trim();
            // Names become INI section headers, so brackets or line breaks would corrupt the file.
            if name.is_empty() || name.contains(['[', ']', '\n', '\r']) {
                return Err(Error::Message(format!(
                    "invalid profile name '{}': it must be non-empty and contain no brackets or line breaks",
                    profile.name
                )));
            }
            if !seen.insert(name) {
                return Err(Error::Message(format!(
                    "profile name '{name}' is used more than once"
                )));
            }
        }
        Ok(())
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            config_version: SUPPORTED_CONFIG_VERSION,
            paths: PathsConfig::default(),
            engine: EngineConfig::default(),
            models: crate::models_config::ModelsConfig::default(),
            profiles: vec![ProfileConfig::default_profile()],
            client: ClientConfig::default(),
            mcp_server: McpServerConfig::default(),
            mcp: Vec::new(),
            audio: AudioConfig::default(),
            images: ImagesConfig::default(),
            voice: VoiceConfig::default(),
            updates: Default::default(),
        }
    }
}

/// Optional overrides for SlimLLM's user data and large downloaded files.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct PathsConfig {
    /// Folder for downloaded engines and models. Defaults to `data_dir`.
    pub install_dir: Option<PathBuf>,
    /// Folder for logs, chats, pictures and other user data.
    pub data_dir: Option<PathBuf>,
}

/// llama-server router-mode settings.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct EngineConfig {
    /// Engine executable name or path. A bare name is resolved through PATH.
    pub command: PathBuf,
    /// Address llama-server binds to. Non-loopback needs `allow_remote` and an API key.
    pub host: String,
    pub port: u16,
    pub allow_remote: bool,
    /// Folder of GGUF files; `None` means `<data dir>/models` if it holds models, else
    /// `models` beside the program.
    pub models_dir: Option<PathBuf>,
    /// `--models-max`: models loaded at the same time (0 = unlimited).
    pub models_max: u32,
    /// `--models-memory-margin`: MiB of VRAM kept free (0 = disabled).
    pub memory_margin_mib: u64,
    /// `--sleep-idle-seconds`: free VRAM after this many idle seconds (0 = never).
    pub idle_sleep_secs: u64,
    pub startup_timeout_secs: u64,
    /// Extra llama-server arguments, one list item per argument.
    pub extra_args: Vec<String>,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            command: PathBuf::from("llama-server"),
            host: "127.0.0.1".to_owned(),
            port: 8080,
            allow_remote: false,
            models_dir: None,
            models_max: 1,
            memory_margin_mib: 0,
            idle_sleep_secs: 0,
            startup_timeout_secs: 120,
            extra_args: Vec::new(),
        }
    }
}

/// A named group of model load settings, rendered as one presets INI section.
///
/// - `name = "default"` without `model`: the global `[*]` section, applied to every model.
/// - another name without `model`: settings for the model whose id (file name without
///   `.gguf`) equals `name`.
/// - with `model` (a GGUF file name in `models_dir` or a path): a new model id `name` that
///   loads that file with these settings, next to the plain file entry.
///
/// Unset values fall back to llama-server's own defaults.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProfileConfig {
    pub name: String,
    pub ctx_size: Option<u32>,
    pub gpu_layers: Option<u32>,
    pub threads: Option<u32>,
    pub model: Option<String>,
    /// Data type of the attention memory (KV cache): `f16` (best quality), `q8_0` or `q4_0`
    /// (smaller, so a longer context fits). Rendered as `cache-type-k` and `cache-type-v`.
    pub cache_type: Option<String>,
    /// `on`, `off` or `auto`. Quantized caches need `on`.
    pub flash_attn: Option<String>,
    /// Thinking tokens a reasoning model may use before it must answer: `-1` no limit, `0`
    /// no thinking. Rendered as `reasoning-budget`. Models that do not think ignore it.
    pub reasoning_budget: Option<i32>,
    /// `true` for an embedding model (Phase 12): llama-server loads it in embedding mode, so
    /// `/v1/embeddings` works and chat does not. Rendered as `embedding = true`.
    pub embedding: Option<bool>,
}

/// Thinking tokens in Default and Length mode (about 20 s for a 27B model on this PC);
/// only Smart thinks without a limit (the user's choice, 2026-11-11).
pub const DEFAULT_REASONING_BUDGET: i32 = 512;

/// The three ways the GUI can reload the model.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadMode {
    /// Longest context that fits in video memory: the engine picks the size itself
    /// (`--fit`), and the cache is stored in 8-bit to make room. Short thinking.
    Length,
    /// Shorter context, full-quality cache, and unlimited thinking: the model keeps more
    /// precision per token and thinks as long as it wants.
    Smart,
    /// The default every model loads with: 32768 context, 8-bit cache, short thinking.
    Balanced,
}

impl LoadMode {
    /// The global profile for this mode.
    #[must_use]
    pub fn profile(self) -> ProfileConfig {
        let base = ProfileConfig::default_profile();
        match self {
            Self::Length => ProfileConfig {
                ctx_size: None,
                ..base
            },
            Self::Balanced => base,
            Self::Smart => ProfileConfig {
                ctx_size: Some(8192),
                cache_type: Some("f16".into()),
                flash_attn: None,
                reasoning_budget: Some(-1),
                ..base
            },
        }
    }
}

/// Replaces (or adds) the global `[[profile]]` in the config file at `path`, keeping every
/// other setting. Creates the file if it does not exist.
pub fn save_default_profile(path: &Path, profile: &ProfileConfig) -> Result<()> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(source) => {
            return Err(Error::ConfigFileRead {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    let mut table: toml::Table = toml::from_str(&text)
        .map_err(|error| Error::Message(format!("invalid configuration TOML: {error}")))?;
    table
        .entry("config_version")
        .or_insert(toml::Value::Integer(SUPPORTED_CONFIG_VERSION));
    let value = toml::Value::try_from(profile)
        .map_err(|error| Error::Message(format!("cannot write the profile: {error}")))?;
    let list = table
        .entry("profile")
        .or_insert_with(|| toml::Value::Array(Vec::new()));
    if let toml::Value::Array(items) = list {
        let is_default = |item: &toml::Value| {
            item.get("name").and_then(|n| n.as_str()) == Some(DEFAULT_PROFILE_NAME)
                && item.get("model").is_none()
        };
        match items.iter().position(is_default) {
            Some(index) => items[index] = value,
            None => items.insert(0, value),
        }
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let out = toml::to_string_pretty(&table)
        .map_err(|error| Error::Message(format!("cannot write the config: {error}")))?;
    // Rewriting drops the user's comments and layout, so the first rewrite keeps the
    // original next to it (Rule 11: never lose user config).
    let backup = path.with_extension("toml.orig");
    if !text.is_empty() && !backup.exists() {
        fs::write(&backup, &text)?;
    }
    fs::write(path, out)?;
    Ok(())
}

/// Goes back to [`LoadMode::Balanced`] when the file still holds one of the other modes. The
/// desktop app has no buttons for them any more, so nobody could leave them there. A global
/// profile somebody wrote themselves stays. Returns whether the file changed.
pub fn return_to_default_mode(path: &Path) -> Result<bool> {
    if !path.exists() {
        return Ok(false);
    }
    let other = |profile: &ProfileConfig| {
        [LoadMode::Length, LoadMode::Smart]
            .iter()
            .any(|mode| *profile == mode.profile())
    };
    if !Config::from_file(path)?.profiles.iter().any(other) {
        return Ok(false);
    }
    save_default_profile(path, &LoadMode::Balanced.profile())?;
    Ok(true)
}

/// Saves the folder for engines and models while keeping every other config setting.
pub fn save_install_dir(path: &Path, install_dir: &Path) -> Result<()> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(source) => {
            return Err(Error::ConfigFileRead {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    let mut table: toml::Table = toml::from_str(&text)
        .map_err(|error| Error::Message(format!("invalid configuration TOML: {error}")))?;
    table
        .entry("config_version")
        .or_insert(toml::Value::Integer(SUPPORTED_CONFIG_VERSION));
    let paths = table
        .entry("paths")
        .or_insert_with(|| toml::Value::Table(toml::Table::new()));
    let Some(paths) = paths.as_table_mut() else {
        return Err(Error::Message(
            "invalid configuration: [paths] must be a table".into(),
        ));
    };
    paths.insert(
        "install_dir".into(),
        toml::Value::String(install_dir.to_string_lossy().into_owned()),
    );
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let out = toml::to_string_pretty(&table)
        .map_err(|error| Error::Message(format!("cannot write the config: {error}")))?;
    let backup = path.with_extension("toml.orig");
    if !text.is_empty() && !backup.exists() {
        fs::write(&backup, &text)?;
    }
    fs::write(path, out)?;
    Ok(())
}

impl ProfileConfig {
    /// The built-in global profile, the GUI's "Default" mode: every model loads with it. A
    /// fixed context stops llama-server from sizing the context to the model's maximum,
    /// which filled 24 GB of VRAM in task 1.3; the 8-bit cache keeps 32768 affordable, and
    /// thinking is capped so reasoning models answer in seconds, not minutes.
    #[must_use]
    pub fn default_profile() -> Self {
        Self {
            name: DEFAULT_PROFILE_NAME.to_owned(),
            ctx_size: Some(32768),
            gpu_layers: Some(99),
            threads: None,
            model: None,
            cache_type: Some("q8_0".into()),
            flash_attn: Some("on".into()),
            reasoning_budget: Some(DEFAULT_REASONING_BUDGET),
            embedding: None,
        }
    }
}

/// The config file `Config::load` reads (it may not exist: then defaults are used).
#[must_use]
pub fn config_file_path(cli_path: Option<&Path>) -> Option<PathBuf> {
    let environment_path = std::env::var_os("SLIMLLM_CONFIG");
    resolve_config_path(
        cli_path,
        environment_path.as_deref(),
        platform_config_path().as_deref(),
    )
}

fn platform_config_path() -> Option<PathBuf> {
    BaseDirs::new().map(|dirs| dirs.config_dir().join("slimllm").join("slimllm.toml"))
}

fn resolve_config_path(
    cli_path: Option<&Path>,
    environment_path: Option<&OsStr>,
    platform_path: Option<&Path>,
) -> Option<PathBuf> {
    cli_path
        .map(Path::to_path_buf)
        .or_else(|| environment_path.map(PathBuf::from))
        .or_else(|| platform_path.map(Path::to_path_buf))
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod tests;
#[cfg(test)]
mod models_config_tests {
    use std::fs;
    use std::path::PathBuf;

    use crate::config::Config;
    use crate::models_config::add_extra_folder;

    #[test]
    fn adding_extra_folder_round_trips_config_and_preserves_backup() {
        let temp = tempfile::tempdir().unwrap();
        let config_path = temp.path().join("config.toml");
        let original = toml::to_string(&Config::default()).unwrap();
        fs::write(&config_path, &original).unwrap();
        let folder = PathBuf::from("D:/user/models");

        add_extra_folder(&config_path, &folder).unwrap();
        add_extra_folder(&config_path, &folder).unwrap();

        let updated: Config = toml::from_str(&fs::read_to_string(&config_path).unwrap()).unwrap();
        assert_eq!(updated.models.extra_folders, vec![folder]);
        assert_eq!(
            fs::read_to_string(config_path.with_extension("toml.orig")).unwrap(),
            original
        );
    }
}
