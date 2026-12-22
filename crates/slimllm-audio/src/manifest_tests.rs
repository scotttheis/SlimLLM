use std::path::Path;

use super::*;

#[test]
fn the_shipped_list_parses() {
    let manifest = Manifest::built_in().unwrap();
    assert_eq!(manifest.models.len(), 10);
    assert!(
        manifest.voice_sets.is_empty(),
        "no one's own voices are built in"
    );
    assert_eq!(manifest.default_model().unwrap().id, "kokoro-82m");
}

#[test]
fn download_only_entries_have_no_files_but_say_where_they_come_from() {
    let manifest = Manifest::built_in().unwrap();
    let from_hf: Vec<_> = manifest
        .models
        .iter()
        .filter(|model| model.files_from == Some(FilesFrom::Huggingface))
        .collect();
    assert_eq!(from_hf.len(), 4);
    for model in from_hf {
        assert!(model.files.is_empty(), "{}", model.id);
        assert_eq!(model.status, ModelStatus::Download);
    }
    // Every entry that has no file list is one of those four.
    assert_eq!(
        manifest
            .models
            .iter()
            .filter(|m| m.files.is_empty())
            .count(),
        4
    );
}

#[test]
fn installed_models_list_files_that_add_up() {
    let manifest = Manifest::built_in().unwrap();
    for model in manifest
        .models
        .iter()
        .filter(|model| model.status == ModelStatus::Installed)
    {
        let sum: u64 = model.files.iter().map(|file| file.bytes).sum();
        assert_eq!(sum, model.size_bytes, "{}", model.id);
    }
}

#[test]
fn pickles_are_marked_for_conversion_and_the_rest_load() {
    let manifest = Manifest::built_in().unwrap();
    let mut converting = 0;
    for model in &manifest.models {
        for file in &model.files {
            let path = Path::new(&file.path);
            // Some listed files (README.md) are neither loaded nor converted; only pickles convert.
            assert_eq!(
                file.convert,
                kind_of(path) == FileKind::Pickle,
                "{}",
                file.path
            );
            converting += usize::from(file.convert);
        }
        for file in model.runtime_files() {
            assert_ne!(
                kind_of(Path::new(&file.path)),
                FileKind::Pickle,
                "{}",
                file.path
            );
        }
    }
    assert!(
        converting >= 2,
        "Kokoro's weights and voice need converting"
    );
}

#[test]
fn a_pickle_is_refused_at_load_time_with_the_way_out() {
    let error = ensure_loadable(Path::new("models/Kokoro/kokoro-v1_0.pth")).unwrap_err();
    assert!(matches!(error, AudioError::PickleRefused { .. }));
    let text = error.to_string();
    assert!(text.contains("slimllm audio convert"), "{text}");
    for name in ["a.pt", "a.PT", "a.bin", "a.ckpt"] {
        assert!(matches!(
            ensure_loadable(Path::new(name)),
            Err(AudioError::PickleRefused { .. })
        ));
    }
    assert!(ensure_loadable(Path::new("model.safetensors")).is_ok());
    assert!(ensure_loadable(Path::new("tokenizer.json")).is_ok());
    assert!(ensure_loadable(Path::new("merges.txt")).is_ok());
    assert!(matches!(
        ensure_loadable(Path::new("voice.exe")),
        Err(AudioError::UnsupportedFile { .. })
    ));
}

const GOOD: &str = r#"
format_version = 1
[[model]]
id = "a"
name = "A"
engine = "kokoro"
dir = "A"
default = true
source = "x"
licence = "MIT"
status = "installed"
files = [{ path = "m.safetensors", bytes = 1, sha256 = "0000000000000000000000000000000000000000000000000000000000000000" }]
"#;

#[test]
fn the_small_good_list_parses() {
    assert!(Manifest::parse(GOOD).is_ok());
}

#[test]
fn damaged_lists_are_refused() {
    let hash = "0".repeat(64);
    let cases = [
        GOOD.replace("format_version = 1", "format_version = 2"),
        GOOD.replace("default = true", "default = false"),
        GOOD.replace("engine = \"kokoro\"", "engine = \"mystery\""),
        GOOD.replace("dir = \"A\"", "dir = \"../A\""),
        GOOD.replace("m.safetensors", "../m.safetensors"),
        GOOD.replace(&hash, "XYZ"),
        GOOD.replace("m.safetensors", "m.pt"),
        GOOD.replace("licence = \"MIT\"", "licence = \"MIT\"\ncolour = \"red\""),
        GOOD.replace("files = [", "files_x = ["),
        format!(
            "{GOOD}\n{}",
            GOOD.replace("default = true", "default = false")
        ),
    ];
    for (index, case) in cases.iter().enumerate() {
        assert!(Manifest::parse(case).is_err(), "case {index} was accepted");
    }
}

#[test]
fn missing_files_names_what_is_absent_or_the_wrong_size() {
    let manifest = Manifest::parse(GOOD).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let model = &manifest.models[0];
    assert_eq!(model.missing_files(dir.path()), ["m.safetensors"]);
    std::fs::create_dir(dir.path().join("A")).unwrap();
    std::fs::write(dir.path().join("A/m.safetensors"), b"12").unwrap();
    assert_eq!(
        model.missing_files(dir.path()),
        ["m.safetensors"],
        "wrong size"
    );
    std::fs::write(dir.path().join("A/m.safetensors"), b"1").unwrap();
    assert!(model.missing_files(dir.path()).is_empty());
}
