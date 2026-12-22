use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::path::Path;

use super::{ScanEnvironment, ScanPlaces, scan};
use crate::config::Config;
use crate::download::Cancel;
use crate::models::hash_cache::HashCache;
use crate::models::{Availability, Entry, FileSpec, Kind, Place};
use sha2::Digest;

#[derive(Default)]
struct FakeEnvironment(HashMap<String, OsString>);

impl ScanEnvironment for FakeEnvironment {
    fn get(&self, name: &str) -> Option<OsString> {
        self.0.get(name).cloned()
    }
}

fn catalog_entry(id: &str, files: &[(&str, &[u8])]) -> Entry {
    Entry {
        id: id.to_owned(),
        kind: Kind::Chat,
        name: id.to_owned(),
        about: String::new(),
        files: files
            .iter()
            .map(|(path, bytes)| FileSpec {
                path: (*path).to_owned(),
                bytes: bytes.len() as u64,
                sha256: hex::encode(sha2::Sha256::digest(bytes)),
                url: String::new(),
            })
            .collect(),
        licence: String::new(),
        gated: false,
        min_vram_mib: None,
        suggested: false,
        place: None,
        engine_id: Some(id.to_owned()),
        page: None,
        local_bytes: None,
        availability: Availability::Download { bytes_left: 0 },
    }
}

fn scan_root(path: &Path) -> ScanPlaces {
    ScanPlaces {
        places: vec![(path.to_path_buf(), "test place".to_owned())],
    }
}

#[test]
fn lm_studio_finds_hash_match_and_ignores_wrong_hash() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("lmstudio");
    let right = root.join("org").join("wanted");
    let wrong = root.join("org").join("other");
    fs::create_dir_all(&right).unwrap();
    fs::create_dir_all(&wrong).unwrap();
    fs::write(right.join("model.bin"), b"correct model").unwrap();
    fs::write(wrong.join("model.bin"), b"wrong model!!").unwrap();
    let catalog = [catalog_entry("wanted", &[("model.bin", b"correct model")])];

    let result = scan(
        &scan_root(&root),
        &catalog,
        &mut HashCache::default(),
        &Cancel::new(),
    );

    assert_eq!(result.matched.len(), 1);
    assert_eq!(
        result.matched[0],
        (
            "wanted".to_owned(),
            Place {
                path: right,
                found_in: Some("test place".to_owned()),
            }
        )
    );
}

#[test]
fn hf_snapshot_matches_only_when_every_file_is_present() {
    let temp = tempfile::tempdir().unwrap();
    let snapshot = temp
        .path()
        .join("models--org--demo")
        .join("snapshots")
        .join("rev");
    fs::create_dir_all(&snapshot).unwrap();
    fs::write(snapshot.join("config.json"), b"config").unwrap();
    fs::write(snapshot.join("weights.bin"), b"weights").unwrap();
    let catalog = [catalog_entry(
        "two-file",
        &[("config.json", b"config"), ("weights.bin", b"weights")],
    )];

    let result = scan(
        &scan_root(temp.path()),
        &catalog,
        &mut HashCache::default(),
        &Cancel::new(),
    );

    assert_eq!(result.matched.len(), 1);
    assert_eq!(result.matched[0].1.path, snapshot);
}

#[test]
fn finds_first_non_catalog_gguf_and_skips_mmproj() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("external");
    fs::create_dir_all(root.join("a")).unwrap();
    fs::create_dir_all(root.join("b")).unwrap();
    for path in [
        root.join("a/model.gguf"),
        root.join("b/model.gguf"),
        root.join("mmproj-model.gguf"),
    ] {
        let file = fs::File::create(path).unwrap();
        file.set_len(50 * 1024 * 1024).unwrap();
    }

    let result = scan(
        &scan_root(&root),
        &[],
        &mut HashCache::default(),
        &Cancel::new(),
    );

    assert_eq!(result.found_gguf.len(), 1);
    assert_eq!(result.found_gguf[0].id, "found:model");
    assert_eq!(
        result.found_gguf[0].place.as_ref().unwrap().path,
        root.join("a/model.gguf")
    );
}

#[test]
fn scanner_does_not_match_beyond_depth_six() {
    let temp = tempfile::tempdir().unwrap();
    let mut deep = temp.path().to_path_buf();
    for part in 0..7 {
        deep.push(format!("d{part}"));
    }

    fs::create_dir_all(&deep).unwrap();
    fs::write(deep.join("model.bin"), b"model").unwrap();
    let catalog = [catalog_entry("deep", &[("model.bin", b"model")])];

    let result = scan(
        &scan_root(temp.path()),
        &catalog,
        &mut HashCache::default(),
        &Cancel::new(),
    );

    assert!(result.matched.is_empty());
}

#[test]
fn standard_places_use_fake_profile_hf_home_and_extra_folders() {
    let temp = tempfile::tempdir().unwrap();
    let profile = temp.path().join("profile");
    let hf_home = temp.path().join("hf");
    let extra = temp.path().join("extra");
    let mut config = Config::default();
    config.paths.data_dir = Some(temp.path().join("data"));
    config.engine.models_dir = Some(temp.path().join("chat-models"));
    config.models.extra_folders.push(extra.clone());
    let env = FakeEnvironment(HashMap::from([
        ("USERPROFILE".to_owned(), profile.clone().into_os_string()),
        ("HF_HOME".to_owned(), hf_home.clone().into_os_string()),
    ]));

    let places = ScanPlaces::standard(&config, &env);

    assert!(
        places
            .places
            .contains(&(profile.join(".lmstudio/models"), "LM Studio".to_owned()))
    );
    assert!(
        places
            .places
            .contains(&(hf_home.join("hub"), "Hugging Face cache".to_owned()))
    );
    assert!(places.places.contains(&(extra, "Added folder".to_owned())));
    let paths = crate::paths::AppPaths::resolve(&config).unwrap();
    assert!(places.places.contains(&(
        config.audio.resolve_models_dir(paths.install_dir()),
        "SlimLLM model folder".to_owned()
    )));
    assert!(places.places.contains(&(
        config.voice.resolve_models_dir(paths.install_dir()),
        "SlimLLM model folder".to_owned()
    )));
    assert!(
        places.places.contains(&(
            config
                .images
                .models_dir(paths.models_dir(), paths.install_dir()),
            "SlimLLM model folder".to_owned()
        ))
    );
}

#[test]
fn gguf_in_audio_models_folder_is_not_suppressed_as_chat_models() {
    let temp = tempfile::tempdir().unwrap();
    let chat = temp.path().join("chat");
    let audio = temp.path().join("audio");
    fs::create_dir_all(&chat).unwrap();
    fs::create_dir_all(&audio).unwrap();
    for path in [chat.join("chat.gguf"), audio.join("audio.gguf")] {
        let file = fs::File::create(path).unwrap();
        file.set_len(50 * 1024 * 1024).unwrap();
    }
    let places = ScanPlaces {
        places: vec![
            (chat, "SlimLLM chat model folder".to_owned()),
            (audio, "SlimLLM model folder".to_owned()),
        ],
    };

    let result = scan(&places, &[], &mut HashCache::default(), &Cancel::new());

    assert_eq!(result.found_gguf.len(), 1);
    assert_eq!(result.found_gguf[0].id, "found:audio");
}
