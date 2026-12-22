use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use super::{build_launch, count_api_keys, is_loopback_host, prepare_launch, render_presets};
use crate::config::{Config, ProfileConfig};
use crate::paths::AppPaths;

fn paths_in(root: &Path) -> AppPaths {
    AppPaths::from_roots(
        root.join("cfg"),
        root.join("data dir with spaces"),
        Some(root.join("my models")),
    )
}

/// Value following `flag`, if the flag is present.
fn value_of<'a>(args: &'a [OsString], flag: &str) -> Option<&'a OsString> {
    args.iter()
        .position(|arg| arg == flag)
        .and_then(|i| args.get(i + 1))
}

#[test]
fn default_config_builds_router_arguments() {
    let paths = paths_in(Path::new("/x"));
    let spec = build_launch(&Config::default(), &paths, 0).unwrap();

    assert_eq!(spec.program, PathBuf::from("llama-server"));
    let args = &spec.args;
    assert_eq!(
        value_of(args, "--models-dir"),
        Some(&paths.models_dir().into())
    );
    assert_eq!(
        value_of(args, "--models-preset"),
        Some(&paths.presets_file().into())
    );
    assert_eq!(value_of(args, "--models-max"), Some(&"1".into()));
    assert_eq!(value_of(args, "--host"), Some(&"127.0.0.1".into()));
    assert_eq!(value_of(args, "--port"), Some(&"8080".into()));
    assert!(args.contains(&"--no-webui".into()));
    // Disabled features and per-model settings stay off the command line.
    for absent in [
        "--api-key-file",
        "--sleep-idle-seconds",
        "--models-memory-margin",
        "-c",
        "--ctx-size",
        "-ngl",
        "--n-gpu-layers",
    ] {
        assert!(!args.contains(&absent.into()), "{absent} in {args:?}");
    }
    assert_eq!(spec.presets_path, paths.presets_file());
}

#[test]
fn paths_with_spaces_stay_single_arguments() {
    let paths = paths_in(Path::new("/x"));
    let spec = build_launch(&Config::default(), &paths, 1).unwrap();
    let key = value_of(&spec.args, "--api-key-file").expect("key file passed");
    assert_eq!(key, &OsString::from(paths.api_key_file()));
    assert!(key.to_string_lossy().contains("data dir with spaces"));
    let models = value_of(&spec.args, "--models-dir").unwrap();
    assert!(models.to_string_lossy().ends_with("my models"));
}

#[test]
fn optional_engine_settings_and_extra_args_are_passed() {
    let mut config = Config::default();
    config.engine.command = PathBuf::from("C:/llama cpp/llama-server.exe");
    config.engine.port = 8181;
    config.engine.models_max = 2;
    config.engine.memory_margin_mib = 1024;
    config.engine.idle_sleep_secs = 300;
    config.engine.extra_args = vec!["--parallel".into(), "2".into()];
    let spec = build_launch(&config, &paths_in(Path::new("/x")), 0).unwrap();

    assert_eq!(spec.program, PathBuf::from("C:/llama cpp/llama-server.exe"));
    assert_eq!(value_of(&spec.args, "--port"), Some(&"8181".into()));
    assert_eq!(value_of(&spec.args, "--models-max"), Some(&"2".into()));
    assert_eq!(
        value_of(&spec.args, "--models-memory-margin"),
        Some(&"1024".into())
    );
    assert_eq!(
        value_of(&spec.args, "--sleep-idle-seconds"),
        Some(&"300".into())
    );
    let tail: Vec<_> = spec.args.iter().rev().take(2).collect();
    assert_eq!(tail, [&OsString::from("2"), &OsString::from("--parallel")]);
}

#[test]
fn remote_host_is_refused_without_opt_in_and_key() {
    let paths = paths_in(Path::new("/x"));
    let mut config = Config::default();
    config.engine.host = "0.0.0.0".into();

    let error = build_launch(&config, &paths, 5).unwrap_err().to_string();
    assert!(error.contains("allow_remote"), "{error}");

    config.engine.allow_remote = true;
    let error = build_launch(&config, &paths, 0).unwrap_err().to_string();
    assert!(error.contains("needs at least one API key"), "{error}");
    assert!(error.contains("api_keys.txt"), "{error}");

    let spec = build_launch(&config, &paths, 1).unwrap();
    assert_eq!(value_of(&spec.args, "--host"), Some(&"0.0.0.0".into()));
    assert!(value_of(&spec.args, "--api-key-file").is_some());
}

#[test]
fn loopback_detection() {
    for host in [
        "127.0.0.1",
        "127.0.0.2",
        "::1",
        "[::1]",
        "localhost",
        "LocalHost",
        "127.0.0.1,::1",
        "/tmp/llama.sock",
    ] {
        assert!(is_loopback_host(host), "{host}");
    }
    for host in [
        "0.0.0.0",
        "192.168.1.5",
        "::",
        "example.com",
        "",
        "127.0.0.1,0.0.0.0",
    ] {
        assert!(!is_loopback_host(host), "{host}");
    }
}

#[test]
fn key_count_ignores_comments_and_blank_lines() {
    assert_eq!(count_api_keys(""), 0);
    assert_eq!(count_api_keys("# game 2026-11-09\n\n  \n"), 0);
    assert_eq!(count_api_keys("# a\nsl-1\n# b\r\nsl-2\r\n"), 2);
}

#[test]
fn presets_render_global_model_and_alias_sections() {
    let models = PathBuf::from("/models dir");
    let profiles = vec![
        ProfileConfig::default_profile(),
        ProfileConfig {
            name: "chimera-apex-7b.Q5_K_M".into(),
            gpu_layers: Some(10),
            ..Default::default()
        },
        ProfileConfig {
            name: "llama-small".into(),
            model: Some("Dark Idol.Q6_K.gguf".into()),
            ctx_size: Some(1024),
            gpu_layers: Some(20),
            threads: Some(6),
            ..Default::default()
        },
    ];
    let ini = render_presets(&profiles, &models).unwrap();
    let alias_model = models.join("Dark Idol.Q6_K.gguf");
    let expected = format!(
        "; Generated by SlimLLM from its config file; edits here are overwritten on every start.\n\
         version = 1\n\
         \n[*]\nctx-size = 32768\nn-gpu-layers = 99\ncache-type-k = q8_0\ncache-type-v = q8_0\n\
         flash-attn = on\nreasoning-budget = 512\n\
         reasoning-budget-message = Okay, I have thought enough. Time to answer.\n\
         \n[chimera-apex-7b.Q5_K_M]\nn-gpu-layers = 10\n\
         \n[llama-small]\nmodel = {}\nctx-size = 1024\nn-gpu-layers = 20\nthreads = 6\n",
        alias_model.display()
    );
    assert_eq!(ini, expected);
}

#[test]
fn absolute_model_paths_are_kept() {
    let tmp = tempfile::tempdir().unwrap();
    let absolute = tmp.path().join("elsewhere").join("m.gguf");
    let profiles = vec![ProfileConfig {
        name: "m".into(),
        model: Some(absolute.to_string_lossy().into_owned()),
        ..Default::default()
    }];
    let ini = render_presets(&profiles, Path::new("/models")).unwrap();
    assert!(
        ini.contains(&format!("model = {}\n", absolute.display())),
        "{ini}"
    );
}

#[test]
fn model_path_with_line_break_is_rejected() {
    let profiles = vec![ProfileConfig {
        name: "bad".into(),
        model: Some("a\n[*]".into()),
        ..Default::default()
    }];
    assert!(render_presets(&profiles, Path::new("/m")).is_err());
}

#[test]
fn prepare_launch_reads_keys_and_writes_presets() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = paths_in(tmp.path());

    let spec = prepare_launch(&Config::default(), &paths).unwrap();
    assert!(value_of(&spec.args, "--api-key-file").is_none());
    assert_eq!(
        fs::read_to_string(paths.presets_file()).unwrap(),
        spec.presets_ini
    );

    fs::write(paths.api_key_file(), "# game 2026-11-09\nsl-abc\n").unwrap();
    let spec = prepare_launch(&Config::default(), &paths).unwrap();
    assert!(value_of(&spec.args, "--api-key-file").is_some());
}

#[test]
fn extra_args_cannot_override_managed_flags() {
    let paths = paths_in(Path::new("/x"));
    for bad in [
        vec!["--host", "0.0.0.0"],
        vec!["--host=0.0.0.0"],
        vec!["--webui"],
        vec!["--ui"],
        vec!["--port", "9000"],
        vec!["--api-key-file", "other.txt"],
        vec!["-m", "model.gguf"],
    ] {
        let mut config = Config::default();
        config.engine.extra_args = bad.iter().map(|s| (*s).to_owned()).collect();
        let error = build_launch(&config, &paths, 1).unwrap_err().to_string();
        assert!(
            error.contains("extra_args must not contain"),
            "{bad:?}: {error}"
        );
    }
    // Values that merely look similar, and other flags, are fine.
    let mut config = Config::default();
    config.engine.extra_args = vec!["--cache-type-k".into(), "q8_0".into(), "--no-webui".into()];
    build_launch(&config, &paths, 0).unwrap();
}

#[test]
fn length_mode_leaves_context_to_the_engine_and_shrinks_the_cache() {
    let profiles = vec![crate::config::LoadMode::Length.profile()];
    let ini = render_presets(&profiles, Path::new("models")).unwrap();
    assert!(!ini.contains("ctx-size"));
    assert!(ini.contains(
        "cache-type-k = q8_0
cache-type-v = q8_0"
    ));
    assert!(ini.contains("flash-attn = on"));
}

#[test]
fn an_embedding_profile_loads_its_model_in_embedding_mode() {
    let profiles = [ProfileConfig {
        name: "nomic".into(),
        model: Some("nomic-embed.gguf".into()),
        embedding: Some(true),
        ..ProfileConfig::default()
    }];
    let ini = render_presets(&profiles, Path::new("/models")).unwrap();
    assert!(ini.contains("[nomic]"), "{ini}");
    assert!(ini.contains("embedding = true"), "{ini}");
    let plain = render_presets(&[ProfileConfig::default_profile()], Path::new("/models")).unwrap();
    assert!(!plain.contains("embedding"), "{plain}");
}

fn register(paths: &AppPaths, file: &Path) {
    use crate::models::Kind;
    use crate::models::places::{PlaceEntry, Places};
    let mut places = Places::default();
    places.set(PlaceEntry {
        id: "found:Found-Q4".to_owned(),
        kind: Kind::Chat,
        path: file.to_path_buf(),
        found_in: None,
    });
    places.save(paths.data_dir()).unwrap();
}

#[test]
fn found_models_get_a_section_with_the_absolute_path() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = paths_in(tmp.path());
    let plain = prepare_launch(&Config::default(), &paths)
        .unwrap()
        .presets_ini;
    assert!(!plain.contains("Found-Q4"));

    let file = tmp.path().join("lm studio").join("Found-Q4.gguf");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "GGUF").unwrap();
    register(&paths, &file);
    let ini = prepare_launch(&Config::default(), &paths)
        .unwrap()
        .presets_ini;
    let expected = format!("\n[Found-Q4]\nmodel = {}\n", file.to_str().unwrap());
    assert!(ini.contains(&expected), "{ini}");
    assert!(ini.starts_with(&plain));
    assert_eq!(fs::read_to_string(paths.presets_file()).unwrap(), ini);
}

#[test]
fn a_found_model_the_models_folder_already_offers_is_not_repeated() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = paths_in(tmp.path());
    fs::create_dir_all(paths.models_dir()).unwrap();
    fs::write(paths.models_dir().join("Found-Q4.gguf"), "GGUF").unwrap();
    let file = tmp.path().join("other").join("Found-Q4.gguf");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "GGUF").unwrap();
    register(&paths, &file);
    let ini = prepare_launch(&Config::default(), &paths)
        .unwrap()
        .presets_ini;
    assert!(!ini.contains("[Found-Q4]"));
}
