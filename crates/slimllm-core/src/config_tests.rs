use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use super::{Config, ProfileConfig, resolve_config_path, save_install_dir};

#[test]
fn missing_fields_use_defaults() {
    let config = Config::from_toml(
        r"
            [engine]
            port = 8181
            idle_sleep_secs = 45
        ",
    )
    .expect("partial config should parse");

    assert_eq!(config.config_version, 1);
    assert_eq!(config.engine.host, "127.0.0.1");
    assert_eq!(config.engine.port, 8181);
    assert!(!config.engine.allow_remote);
    assert_eq!(config.engine.models_dir, None);
    assert_eq!(config.engine.models_max, 1);
    assert_eq!(config.engine.memory_margin_mib, 0);
    assert_eq!(config.engine.idle_sleep_secs, 45);
    assert_eq!(config.engine.startup_timeout_secs, 120);
    assert!(config.engine.extra_args.is_empty());
    assert_eq!(config.paths.install_dir, None);
    assert_eq!(config.paths.data_dir, None);
    assert_eq!(config.profiles, vec![ProfileConfig::default_profile()]);
}

#[test]
fn save_install_dir_preserves_settings_and_the_first_backup() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slimllm.toml");
    let data_dir = dir.path().join("user data");
    let first_install_dir = dir.path().join("first install");
    let second_install_dir = dir.path().join("second install");
    let original = format!(
        "config_version = 1\n\n[paths]\ndata_dir = {:?}\n\n[engine]\nport = 8181\n",
        data_dir.to_string_lossy()
    );
    fs::write(&path, &original).unwrap();

    save_install_dir(&path, &first_install_dir).unwrap();
    let saved = Config::from_file(&path).unwrap();
    assert_eq!(
        saved.paths.install_dir.as_deref(),
        Some(first_install_dir.as_path())
    );
    assert_eq!(saved.paths.data_dir.as_deref(), Some(data_dir.as_path()));
    assert_eq!(saved.engine.port, 8181);
    assert_eq!(
        fs::read_to_string(path.with_extension("toml.orig")).unwrap(),
        original
    );

    save_install_dir(&path, &second_install_dir).unwrap();
    let saved = Config::from_file(&path).unwrap();
    assert_eq!(
        saved.paths.install_dir.as_deref(),
        Some(second_install_dir.as_path())
    );
    assert_eq!(
        fs::read_to_string(path.with_extension("toml.orig")).unwrap(),
        original
    );
}

#[test]
fn profiles_parse_and_replace_the_default() {
    let config = Config::from_toml(
        r#"
            [[profile]]
            name = "default"
            ctx_size = 8192

            [[profile]]
            name = "llama-small"
            model = "DarkIdol.Q6_K.gguf"
            ctx_size = 1024
            gpu_layers = 20
            threads = 6
        "#,
    )
    .expect("profiles should parse");

    assert_eq!(config.profiles.len(), 2);
    assert_eq!(config.profiles[0].ctx_size, Some(8192));
    assert_eq!(config.profiles[0].gpu_layers, None);
    assert_eq!(
        config.profiles[1],
        ProfileConfig {
            name: "llama-small".into(),
            ctx_size: Some(1024),
            gpu_layers: Some(20),
            threads: Some(6),
            model: Some("DarkIdol.Q6_K.gguf".into()),
            ..Default::default()
        }
    );
}

#[test]
fn load_mode_replaces_only_the_default_profile() {
    let dir = std::env::temp_dir().join(format!("slimllm-mode-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("slimllm.toml");
    fs::write(
        &path,
        "config_version = 1

[engine]
port = 8181
",
    )
    .unwrap();
    super::save_default_profile(&path, &super::LoadMode::Length.profile()).unwrap();
    super::save_default_profile(&path, &super::LoadMode::Smart.profile()).unwrap();
    let config = Config::from_file(&path).unwrap();
    assert_eq!(config.engine.port, 8181);
    assert_eq!(config.profiles.len(), 1);
    assert_eq!(config.profiles[0].ctx_size, Some(8192));
    assert_eq!(config.profiles[0].cache_type.as_deref(), Some("f16"));
    // The app's window goes back to the default, once, and leaves other settings alone.
    assert!(super::return_to_default_mode(&path).unwrap());
    let config = Config::from_file(&path).unwrap();
    assert_eq!(config.profiles, [super::LoadMode::Balanced.profile()]);
    assert_eq!(config.engine.port, 8181);
    assert!(!super::return_to_default_mode(&path).unwrap());
    // The first rewrite kept the original file, comments and all.
    let original = fs::read_to_string(dir.join("slimllm.toml.orig")).unwrap();
    assert!(original.contains("port = 8181") && !original.contains("profile"));
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn duplicate_or_bad_profile_names_are_rejected() {
    let duplicate = Config::from_toml("[[profile]]\nname = \"a\"\n[[profile]]\nname = \"a\"\n")
        .expect_err("duplicate names must fail");
    assert!(
        duplicate.to_string().contains("more than once"),
        "{duplicate}"
    );

    for bad in ["\"\"", "\"x]y\""] {
        let error = Config::from_toml(&format!("[[profile]]\nname = {bad}\n"))
            .expect_err("bad name must fail");
        assert!(
            error.to_string().contains("invalid profile name"),
            "{error}"
        );
    }
}

#[test]
fn old_and_misspelled_keys_are_rejected() {
    for toml in [
        "[server]\nport = 1",
        "[defaults]\nctx_size = 1",
        "[engine]\nprot = 1",
    ] {
        let error = Config::from_toml(toml).expect_err("unknown keys must fail");
        assert!(
            error.to_string().contains("invalid configuration TOML"),
            "{error}"
        );
    }
}

#[test]
fn example_config_file_parses() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("config")
        .join("slimllm.example.toml");

    let config = Config::from_file(path).expect("example config should parse");
    let defaults = Config::default();
    assert_eq!(config.engine.port, defaults.engine.port);
    assert_eq!(config.engine.models_max, defaults.engine.models_max);
    assert_eq!(config.profiles, defaults.profiles);
}

#[test]
fn unknown_config_version_returns_a_clear_error() {
    let error =
        Config::from_toml("config_version = 9").expect_err("unsupported versions must be rejected");

    assert!(
        error.to_string().contains("config_version 9"),
        "unexpected error: {error}"
    );
}

#[test]
fn load_reads_an_explicit_config_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slimllm.toml");
    fs::write(&path, "config_version = 1\n[engine]\nport = 8182\n").unwrap();

    let config = Config::load(Some(&path)).expect("explicit config should load");

    assert_eq!(config.engine.port, 8182);
}

#[test]
fn config_source_precedence_is_cli_then_environment_then_platform() {
    let cli = Path::new("cli.toml");
    let environment = OsStr::new("environment.toml");
    let platform = Path::new("platform.toml");

    assert_eq!(
        resolve_config_path(Some(cli), Some(environment), Some(platform)).as_deref(),
        Some(cli)
    );
    assert_eq!(
        resolve_config_path(None, Some(environment), Some(platform)).as_deref(),
        Some(Path::new("environment.toml"))
    );
    assert_eq!(
        resolve_config_path(None, None, Some(platform)).as_deref(),
        Some(platform)
    );
    assert_eq!(resolve_config_path(None, None, None), None);
}
