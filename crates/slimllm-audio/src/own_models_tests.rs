use std::fs;

use super::*;

fn folder(root: &Path, name: &str, config: &str, files: &[&str]) -> PathBuf {
    let dir = root.join(name);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("config.json"), config).unwrap();
    for file in files {
        fs::write(dir.join(file), b"x").unwrap();
    }
    dir
}

#[test]
fn engines_are_recognised_from_config() {
    let tmp = tempfile::tempdir().unwrap();
    let qwen = folder(
        tmp.path(),
        "q",
        r#"{"model_type":"qwen3_tts"}"#,
        &["model.safetensors", "tokenizer.json"],
    );
    assert_eq!(check_folder(&qwen).unwrap(), "qwen3-tts");
    let vibe = folder(
        tmp.path(),
        "v",
        r#"{"model_type":"vibevoice"}"#,
        &["model.safetensors", "tokenizer.json"],
    );
    assert_eq!(check_folder(&vibe).unwrap(), "vibevoice");
    let kokoro = folder(
        tmp.path(),
        "k",
        r#"{"istftnet":{}}"#,
        &["kokoro.safetensors"],
    );
    assert_eq!(check_folder(&kokoro).unwrap(), "kokoro");
}

#[test]
fn pickles_missing_parts_and_unknown_engines_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    for (name, config, files, expect) in [
        (
            "pt",
            r#"{"istftnet":{}}"#,
            vec!["m.safetensors", "voices.pt"],
            "PyTorch",
        ),
        ("pth", r#"{"istftnet":{}}"#, vec!["m.pth"], "PyTorch"),
        (
            "bin",
            r#"{"model_type":"vibevoice"}"#,
            vec!["pytorch_model.bin"],
            "PyTorch",
        ),
        ("noweights", r#"{"istftnet":{}}"#, vec![], "no .safetensors"),
        (
            "notok",
            r#"{"model_type":"qwen3_tts"}"#,
            vec!["m.safetensors"],
            "tokenizer.json",
        ),
        (
            "unknown",
            r#"{"model_type":"bark"}"#,
            vec!["m.safetensors"],
            "unknown model type",
        ),
    ] {
        let dir = folder(tmp.path(), name, config, &files);
        let error = check_folder(&dir).unwrap_err().to_string();
        assert!(error.contains(expect), "{name}: {error}");
    }
    assert!(check_folder(&tmp.path().join("missing")).is_err());
}

#[test]
fn add_list_and_remove_never_touch_the_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let dir = folder(
        tmp.path(),
        "My Narrator",
        r#"{"model_type":"vibevoice"}"#,
        &["model.safetensors", "tokenizer.json"],
    );
    let added = add(&data, &dir, None).unwrap();
    assert_eq!(added.id, "own-my-narrator");
    assert_eq!(added.engine, "vibevoice");
    assert_eq!(list(&data), vec![added.clone()]);
    assert!(
        add(&data, &dir, Some("Other")).is_err(),
        "same folder twice"
    );
    assert!(remove(&data, &added.id).unwrap());
    assert!(!remove(&data, &added.id).unwrap());
    assert!(list(&data).is_empty());
    assert!(dir.join("model.safetensors").is_file());
}
