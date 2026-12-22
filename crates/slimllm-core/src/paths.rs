//! Locations of SlimLLM's config, data, log, chat and model directories.

use std::fs;
use std::path::{Path, PathBuf};

use directories::BaseDirs;

use crate::config::Config;
use crate::{Error, Result};

const APP_DIR_NAME: &str = "slimllm";
/// File in the data folder holding the models folder picked in the app.
const CHOSEN_MODELS_FILE: &str = "models_folder.txt";

/// Where models go when nobody has said: the data folder's `models` if it already holds
/// some, else `models` beside the program (not under Program Files, which cannot be written).
fn default_models_folder(data_dir: &Path, app_dir: &Path) -> PathBuf {
    let before = data_dir.join("models");
    let locked = ["ProgramFiles", "ProgramFiles(x86)"]
        .iter()
        .filter_map(std::env::var_os)
        .any(|root| app_dir.starts_with(root));
    if locked || holds_model(&before, 3) {
        before
    } else {
        app_dir.join("models")
    }
}

/// True when a GGUF file is in `dir` or at most `depth` folders below it.
fn holds_model(dir: &Path, depth: usize) -> bool {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .any(|entry| {
            let path = entry.path();
            if path.is_dir() {
                depth > 0 && holds_model(&path, depth - 1)
            } else {
                path.extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("gguf"))
            }
        })
}

fn chosen_models_folder(data_dir: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(data_dir.join(CHOSEN_MODELS_FILE)).ok()?;
    let path = PathBuf::from(text.trim());
    (!text.trim().is_empty() && path.is_dir()).then_some(path)
}

/// Resolved directory layout for one SlimLLM installation.
///
/// Logs and chats live in the data dir; engines and default model folders use the install dir.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppPaths {
    config_dir: PathBuf,
    data_dir: PathBuf,
    install_dir: PathBuf,
    models_dir: PathBuf,
}

impl AppPaths {
    /// Resolves paths from config overrides, falling back to platform defaults
    /// (`<config dir>/slimllm`, `<local data dir>/slimllm`, `<install dir>/models`).
    pub fn resolve(config: &Config) -> Result<Self> {
        let base = BaseDirs::new().ok_or_else(|| {
            Error::Message("cannot find the user's home directory to place SlimLLM files".into())
        })?;
        let data_dir = config
            .paths
            .data_dir
            .clone()
            .unwrap_or_else(|| base.data_local_dir().join(APP_DIR_NAME));
        let install_dir = config
            .paths
            .install_dir
            .clone()
            .unwrap_or_else(|| data_dir.clone());
        // A folder chosen in the app wins over the config file.
        let models_dir = chosen_models_folder(&data_dir)
            .or_else(|| config.engine.models_dir.clone())
            .unwrap_or_else(|| {
                let moved = config.paths.data_dir.is_some() || config.paths.install_dir.is_some();
                match std::env::current_exe()
                    .ok()
                    .as_deref()
                    .and_then(Path::parent)
                {
                    Some(app) if cfg!(windows) && !moved => default_models_folder(&data_dir, app),
                    _ => install_dir.join("models"),
                }
            });
        Ok(Self::from_roots_with_install(
            base.config_dir().join(APP_DIR_NAME),
            data_dir,
            install_dir,
            Some(models_dir),
        ))
    }

    /// Remembers `folder` as the models folder (it overrides `[engine] models_dir`). Takes
    /// effect for paths resolved afterwards.
    pub fn save_models_folder(&self, folder: &Path) -> Result<()> {
        ensure_dir(&self.data_dir)?;
        let file = self.data_dir.join(CHOSEN_MODELS_FILE);
        fs::write(&file, folder.to_string_lossy().as_bytes())
            .map_err(|error| Error::Message(format!("cannot write '{}': {error}", file.display())))
    }

    /// Builds the legacy layout from explicit roots; `models_dir` defaults to `<data_dir>/models`.
    #[must_use]
    pub fn from_roots(config_dir: PathBuf, data_dir: PathBuf, models_dir: Option<PathBuf>) -> Self {
        Self::from_roots_with_install(config_dir, data_dir.clone(), data_dir, models_dir)
    }

    /// Builds the layout from separate data and install roots. The model folder defaults to
    /// `<install_dir>/models`.
    #[must_use]
    pub fn from_roots_with_install(
        config_dir: PathBuf,
        data_dir: PathBuf,
        install_dir: PathBuf,
        models_dir: Option<PathBuf>,
    ) -> Self {
        let models_dir = models_dir.unwrap_or_else(|| install_dir.join("models"));
        Self {
            config_dir,
            data_dir,
            install_dir,
            models_dir,
        }
    }

    #[must_use]
    pub fn config_dir(&self) -> &Path {
        &self.config_dir
    }

    #[must_use]
    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    #[must_use]
    pub fn install_dir(&self) -> &Path {
        &self.install_dir
    }

    #[must_use]
    pub fn logs_dir(&self) -> PathBuf {
        self.data_dir.join("logs")
    }

    #[must_use]
    pub fn chats_dir(&self) -> PathBuf {
        self.data_dir.join("chats")
    }

    #[must_use]
    pub fn models_dir(&self) -> &Path {
        &self.models_dir
    }

    /// llama-server `--api-key-file`: one key per line, `#` lines are comments.
    #[must_use]
    pub fn api_key_file(&self) -> PathBuf {
        self.data_dir.join(crate::secret::API_KEY_FILE)
    }

    /// Generated `--models-preset` INI, rewritten from the config on every engine start.
    #[must_use]
    pub fn presets_file(&self) -> PathBuf {
        self.data_dir.join("presets.ini")
    }

    /// System prompts (personalities) for the chat clients (task 5.6).
    #[must_use]
    pub fn chat_presets_file(&self) -> PathBuf {
        self.data_dir.join("chat_presets.json")
    }

    /// Creates every directory that does not exist yet. Existing directories
    /// and their contents are left untouched.
    pub fn ensure_all(&self) -> Result<()> {
        for dir in [
            self.config_dir.clone(),
            self.data_dir.clone(),
            self.install_dir.clone(),
            self.logs_dir(),
            self.chats_dir(),
            self.models_dir.clone(),
        ] {
            ensure_dir(&dir)?;
        }
        Ok(())
    }
}

/// Creates `dir` (and parents) if missing and returns it.
pub fn ensure_dir(dir: &Path) -> Result<&Path> {
    fs::create_dir_all(dir).map_err(|source| {
        Error::Message(format!(
            "cannot create directory '{}': {source}",
            dir.display()
        ))
    })?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use super::{AppPaths, default_models_folder};
    use crate::config::Config;

    #[test]
    fn layout_is_derived_from_data_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("data dir with spaces");
        let paths = AppPaths::from_roots(tmp.path().join("cfg"), data.clone(), None);

        assert_eq!(paths.config_dir(), tmp.path().join("cfg"));
        assert_eq!(paths.data_dir(), data);
        assert_eq!(paths.logs_dir(), data.join("logs"));
        assert_eq!(paths.chats_dir(), data.join("chats"));
        assert_eq!(paths.models_dir(), data.join("models"));
    }

    #[test]
    fn models_dir_override_is_used() {
        let tmp = tempfile::tempdir().unwrap();
        let models = tmp.path().join("my models");
        let paths = AppPaths::from_roots(
            tmp.path().join("cfg"),
            tmp.path().join("data"),
            Some(models.clone()),
        );
        assert_eq!(paths.models_dir(), models);
    }

    #[test]
    fn separate_install_dir_holds_downloads_while_user_data_stays_in_data_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let data = tmp.path().join("user data");
        let install = tmp.path().join("large files");
        let mut config = Config::default();
        config.paths.data_dir = Some(data.clone());
        config.paths.install_dir = Some(install.clone());

        let paths = AppPaths::resolve(&config).unwrap();

        assert_eq!(paths.data_dir(), data);
        assert_eq!(paths.install_dir(), install);
        assert_eq!(paths.models_dir(), install.join("models"));
        assert_eq!(paths.logs_dir(), data.join("logs"));
        assert_eq!(paths.chats_dir(), data.join("chats"));
        paths.ensure_all().unwrap();
        assert!(install.is_dir());
        assert!(paths.models_dir().is_dir());
    }

    #[test]
    fn ensure_all_creates_missing_dirs_and_keeps_existing_files() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::from_roots(
            tmp.path().join("cfg"),
            tmp.path().join("a").join("b").join("data"),
            None,
        );
        paths.ensure_all().unwrap();
        for dir in [
            paths.config_dir().to_path_buf(),
            paths.data_dir().to_path_buf(),
            paths.logs_dir(),
            paths.chats_dir(),
            paths.models_dir().to_path_buf(),
        ] {
            assert!(dir.is_dir(), "{} should exist", dir.display());
        }

        let keep = paths.chats_dir().join("keep.json");
        fs::write(&keep, "{}").unwrap();
        paths.ensure_all().unwrap();
        assert_eq!(fs::read_to_string(&keep).unwrap(), "{}");
    }

    #[test]
    fn ensure_dir_reports_the_failing_path() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("not-a-dir");
        fs::write(&file, "x").unwrap();
        let err = super::ensure_dir(&file.join("child")).unwrap_err();
        assert!(err.to_string().contains("not-a-dir"), "{err}");
    }

    #[test]
    fn resolve_honours_config_overrides() {
        let mut config = Config::default();
        config.paths.data_dir = Some(PathBuf::from("custom-data"));
        config.engine.models_dir = Some(PathBuf::from("custom-models"));
        let paths = AppPaths::resolve(&config).unwrap();
        assert_eq!(paths.data_dir(), PathBuf::from("custom-data"));
        assert_eq!(paths.models_dir(), PathBuf::from("custom-models"));
        assert!(paths.config_dir().ends_with("slimllm"));
    }

    #[test]
    fn the_default_folder_keeps_existing_models_else_sits_beside_the_program() {
        let tmp = tempfile::tempdir().unwrap();
        let (data, app) = (tmp.path().join("data"), tmp.path().join("app"));
        assert_eq!(default_models_folder(&data, &app), app.join("models"));
        let kept = data.join("models").join("Some Model");
        fs::create_dir_all(&kept).unwrap();
        fs::write(kept.join("m.gguf"), [0]).unwrap();
        assert_eq!(default_models_folder(&data, &app), data.join("models"));
    }
}
