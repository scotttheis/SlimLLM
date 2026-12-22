use super::*;

fn spec(path: &str, bytes: u64, sha: &str) -> FileSpec {
    FileSpec {
        path: path.into(),
        bytes,
        sha256: sha.into(),
        url: String::new(),
        source_in_repo: String::new(),
    }
}

// SHA-256 of the three bytes "abc".
const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

#[test]
fn the_built_in_list_parses_and_has_every_role() {
    let manifest = Manifest::built_in().expect("built-in list is valid");
    for role in KNOWN_ROLES {
        assert!(
            manifest.models.iter().any(|m| m.role == role),
            "no model with role {role}"
        );
    }
    let cloning = manifest.model("pocket-tts-cloning").expect("cloning entry");
    assert!(cloning.gated);
    assert_eq!(
        cloning.files[0].sha256.len(),
        64,
        "cloning weights are pinned"
    );
}

#[test]
fn a_good_file_verifies_and_a_changed_one_does_not() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("m").join("a.onnx");
    std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
    std::fs::write(&path, b"abc").expect("write");
    verify_file(&path, &spec("a.onnx", 3, ABC)).expect("hash matches");

    std::fs::write(&path, b"abd").expect("rewrite");
    let error = verify_file(&path, &spec("a.onnx", 3, ABC)).expect_err("changed content");
    assert!(matches!(error, VoiceError::BadHash { .. }), "{error}");

    std::fs::write(&path, b"abcd").expect("rewrite");
    let error = verify_file(&path, &spec("a.onnx", 3, ABC)).expect_err("wrong size");
    assert!(error.to_string().contains("4 bytes"), "{error}");
}

#[test]
fn a_missing_file_says_where_to_get_it() {
    let dir = tempfile::tempdir().expect("tempdir");
    let error = verify_file(&dir.path().join("none.onnx"), &spec("none.onnx", 3, ABC))
        .expect_err("missing");
    assert!(matches!(error, VoiceError::Missing { .. }));
    assert!(error.to_string().contains("fetch-voice-models"));
}

#[test]
fn pickle_and_unknown_formats_are_refused() {
    for name in [
        "voice.pt",
        "w.pth",
        "w.bin",
        "w.ckpt",
        "w.pkl",
        "noext",
        "a.safetensors.exe",
    ] {
        assert!(
            matches!(ensure_loadable(name), Err(VoiceError::Refused(_))),
            "{name} must be refused"
        );
    }
    for name in [
        "a.safetensors",
        "B.ONNX",
        "tokenizer.json",
        "x/y/z.safetensors",
    ] {
        ensure_loadable(name).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
    // Refused before any file access, even when the file would exist.
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("w.pt");
    std::fs::write(&path, b"abc").expect("write");
    assert!(matches!(
        verify_file(&path, &spec("w.pt", 3, ABC)),
        Err(VoiceError::Refused(_))
    ));
}

fn list(files: &str, extra: &str) -> String {
    format!(
        "format_version = 1\n[[model]]\nid = \"m\"\nname = \"M\"\ndir = \"m\"\nrole = \"tts\"\n\
         source = \"s\"\nlicence = \"MIT\"\n{extra}\nfiles = [{files}]\n"
    )
}

#[test]
fn bad_lists_are_rejected_with_a_reason() {
    let ok = format!("{{ path = \"a.onnx\", bytes = 3, sha256 = \"{ABC}\" }}");
    Manifest::parse(&list(&ok, "")).expect("sample list is valid");

    let cases = [
        (list(&ok.replace(ABC, "XYZ"), ""), "sha256"),
        (list(&ok.replace("a.onnx", "a.pt"), ""), "Refused"),
        (
            list(&ok.replace("a.onnx", "../a.onnx"), ""),
            "plain relative",
        ),
        (
            list(&ok.replace("a.onnx", "C:/a.onnx"), ""),
            "plain relative",
        ),
        (list(&format!("{ok}, {ok}"), ""), "twice"),
        (list(&ok, "bogus = 1"), "bogus"),
        (
            list(&ok, "").replace("role = \"tts\"", "role = \"x\""),
            "role",
        ),
        (
            list(&ok, "").replace("format_version = 1", "format_version = 9"),
            "format_version",
        ),
        (
            list(&ok, "").replace("dir = \"m\"", "dir = \"..\""),
            "plain folder",
        ),
    ];
    for (text, needle) in cases {
        let error = Manifest::parse(&text).expect_err(needle).to_string();
        assert!(error.contains(needle), "wanted '{needle}' in: {error}");
    }
}

#[test]
fn an_empty_hash_is_allowed_only_for_a_gated_model() {
    let empty = "{ path = \"a.safetensors\", bytes = 3, sha256 = \"\" }";
    assert!(Manifest::parse(&list(empty, "")).is_err());
    Manifest::parse(&list(empty, "gated = true")).expect("gated may be unpinned");
}

/// Real files: `SLIMLLM_VOICE_MODELS=C:\Models\Voice cargo nextest run --run-ignored only -p slimllm-voice`.
#[test]
#[ignore = "needs the fetched voice models"]
fn every_pinned_file_on_this_pc_matches_its_hash() {
    let dir = std::env::var("SLIMLLM_VOICE_MODELS").expect("set SLIMLLM_VOICE_MODELS");
    let manifest = Manifest::built_in().expect("built-in list");
    for model in manifest.models.iter().filter(|m| !m.gated) {
        model
            .verify(Path::new(&dir))
            .unwrap_or_else(|e| panic!("{}: {e}", model.id));
    }
}

fn place(id: &str, path: &Path) -> slimllm_core::models::places::PlaceEntry {
    slimllm_core::models::places::PlaceEntry {
        id: id.into(),
        kind: Kind::Voice,
        path: path.to_path_buf(),
        found_in: None,
    }
}

/// Makes every listed file of `spec` under `folder` with the listed size (zeros).
fn make_files(spec: &ModelSpec, folder: &Path) {
    for file in &spec.files {
        let path = folder.join(&file.path);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
        std::fs::File::create(&path)
            .and_then(|f| f.set_len(file.bytes))
            .expect("make file");
    }
}

#[test]
fn a_registered_place_wins() {
    let manifest = Manifest::built_in().expect("built-in list");
    let spec = manifest.model("silero-vad").expect("silero");
    let temp = tempfile::tempdir().expect("tempdir");
    let found = temp.path().join("found");
    make_files(spec, &found);
    let mut places = Places::default();
    places.set(place("silero-vad", &found));
    let models = temp.path().join("models");
    assert_eq!(spec.model_dir(&models, &places), found);
    assert_eq!(model_folder("silero-vad", &models, &places), found);
}

#[test]
fn an_incomplete_or_unregistered_place_falls_back() {
    let manifest = Manifest::built_in().expect("built-in list");
    let spec = manifest.model("silero-vad").expect("silero");
    let temp = tempfile::tempdir().expect("tempdir");
    let models = temp.path().join("models");
    let normal = models.join(&spec.dir);
    assert_eq!(spec.model_dir(&models, &Places::default()), normal);
    let found = temp.path().join("found");
    std::fs::create_dir_all(&found).expect("mkdir");
    let mut places = Places::default();
    places.set(place("silero-vad", &found));
    assert_eq!(spec.model_dir(&models, &places), normal);
    make_files(spec, &found);
    let first = &spec.files[0];
    std::fs::File::create(found.join(&first.path))
        .and_then(|f| f.set_len(first.bytes + 1))
        .expect("wrong size");
    assert_eq!(spec.model_dir(&models, &places), normal);
}
