use std::path::{Path, PathBuf};

use super::{ImagesConfig, remember_models_dir};
use crate::config::Config;

#[test]
fn defaults_match_the_design() {
    let images = Config::default().images;
    assert!(images.enabled);
    assert_eq!(images.models_dir, None);
    assert_eq!(images.engine, None);
}

#[test]
fn a_file_without_images_section_gets_defaults() {
    let config = Config::from_toml("config_version = 1\n").unwrap();
    assert_eq!(config.images, ImagesConfig::default());
}

#[test]
fn values_round_trip() {
    let config = Config::from_toml(
        "config_version = 1\n[images]\nenabled = false\nmodels_dir = \"C:/Models/Img\"\n\
         engine = \"C:/e/engine.exe\"\n",
    )
    .unwrap();
    assert!(!config.images.enabled);
    assert_eq!(
        config.images.models_dir,
        Some(PathBuf::from("C:/Models/Img"))
    );
    assert_eq!(config.images.engine, Some(PathBuf::from("C:/e/engine.exe")));
    let text = toml::to_string(&config).unwrap();
    let again = Config::from_toml(&text).unwrap();
    assert_eq!(again.images, config.images);
}

#[test]
fn unknown_key_is_refused() {
    let result = Config::from_toml("config_version = 1\n[images]\nbogus = 1\n");
    assert!(result.is_err());
}

#[test]
fn models_dir_default_and_override() {
    let (chat, data) = (Path::new("C"), Path::new("D"));
    let default = if cfg!(target_os = "macos") {
        "D/image-models"
    } else {
        "C/Image"
    };
    assert_eq!(
        ImagesConfig::default().models_dir(chat, data),
        PathBuf::from(default)
    );
    let custom = ImagesConfig {
        models_dir: Some(PathBuf::from("X")),
        ..ImagesConfig::default()
    };
    assert_eq!(custom.models_dir(chat, data), PathBuf::from("X"));
}

#[test]
fn the_folder_is_remembered_once_and_keeps_other_settings() {
    let tmp = tempfile::tempdir().unwrap();
    let file = tmp.path().join("slimllm.toml");
    std::fs::write(&file, "config_version = 1\n[images]\nenabled = false\n").unwrap();
    remember_models_dir(&file, Path::new("first")).unwrap();
    remember_models_dir(&file, Path::new("second")).unwrap();
    let images = Config::from_toml(&std::fs::read_to_string(&file).unwrap())
        .unwrap()
        .images;
    assert!(!images.enabled);
    assert_eq!(images.models_dir, Some(PathBuf::from("first")));
    assert!(tmp.path().join("slimllm.toml.orig").is_file());
}
