use super::*;

struct Rig {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    hub: Hub,
}

fn rig() -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let paths = AppPaths::from_roots(
        root.join("cfg"),
        root.join("data"),
        Some(root.join("models")),
    );
    std::fs::create_dir_all(root.join("models")).unwrap();
    let hub = Hub::new(
        Config::default(),
        paths,
        Some(root.join("cfg").join("config.toml")),
    );
    Rig {
        _tmp: tmp,
        root,
        hub,
    }
}

fn starter(id: &str, name: &str, bytes: u64, min_vram_mib: u64) -> StarterModel {
    StarterModel {
        id: id.into(),
        name: name.into(),
        about: String::new(),
        file: format!("{name}.gguf"),
        bytes,
        sha256: "0".repeat(64),
        url: format!("https://example.invalid/{name}.gguf"),
        licence: "MIT".into(),
        min_vram_mib,
        mmproj: None,
    }
}

fn starters() -> Vec<StarterModel> {
    vec![
        starter("small", "Small", 1000, 6000),
        starter("medium", "Medium", 2000, 12000),
        starter("large", "Large", 3000, 20000),
    ]
}

fn sized_file(path: &Path, bytes: u64) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::File::create(path).unwrap().set_len(bytes).unwrap();
}

fn chat(rig: &Rig, vram: Option<u64>) -> Vec<Entry> {
    rig.hub.list_with(Some(Kind::Chat), &starters(), vram)
}

fn find<'a>(entries: &'a [Entry], id: &str) -> &'a Entry {
    entries
        .iter()
        .find(|e| e.id == id)
        .unwrap_or_else(|| panic!("no entry {id}"))
}

#[test]
fn a_starter_is_a_download_until_its_file_of_the_right_size_is_in_the_models_folder() {
    let rig = rig();
    let entries = chat(&rig, None);
    assert_eq!(
        find(&entries, "small").availability,
        Availability::Download { bytes_left: 1000 }
    );
    assert_eq!(find(&entries, "small").engine_id.as_deref(), Some("Small"));

    sized_file(&rig.root.join("models/Small.gguf"), 999);
    assert!(matches!(
        find(&chat(&rig, None), "small").availability,
        Availability::Download { .. }
    ));

    sized_file(&rig.root.join("models/Small.gguf"), 1000);
    let entries = chat(&rig, None);
    let small = find(&entries, "small");
    assert_eq!(small.availability, Availability::Ready);
    assert_eq!(small.place.as_ref().unwrap().found_in, None);
}

#[test]
fn a_partial_download_counts_only_what_is_left() {
    let rig = rig();
    sized_file(&rig.root.join("models/Medium.gguf.part"), 500);
    let entries = chat(&rig, None);
    assert_eq!(
        find(&entries, "medium").availability,
        Availability::Download { bytes_left: 1500 }
    );
}

#[test]
fn a_starter_in_a_registered_place_is_ready_there() {
    let rig = rig();
    let elsewhere = rig.root.join("lmstudio/Large.gguf");
    sized_file(&elsewhere, 3000);
    let mut places = Places::default();
    places.set(PlaceEntry {
        id: "large".into(),
        kind: Kind::Chat,
        path: elsewhere.clone(),
        found_in: Some("LM Studio".into()),
    });
    places.save(&rig.root.join("data")).unwrap();
    let entries = chat(&rig, None);
    let large = find(&entries, "large");
    assert_eq!(large.availability, Availability::Ready);
    assert_eq!(
        large.place,
        Some(Place {
            path: elsewhere,
            found_in: Some("LM Studio".into())
        })
    );
    assert_eq!(
        entries
            .iter()
            .filter(|e| e.engine_id.as_deref() == Some("Large"))
            .count(),
        1
    );
}

#[test]
fn other_models_in_the_folder_are_ready_and_a_found_file_is_listed_once() {
    let rig = rig();
    sized_file(&rig.root.join("models/Mine-Q4.gguf"), 10);
    let found = rig.root.join("lmstudio/Theirs-Q8.gguf");
    sized_file(&found, 10);
    let mut places = Places::default();
    places.set(PlaceEntry {
        id: "found:Theirs-Q8".into(),
        kind: Kind::Chat,
        path: found.clone(),
        found_in: Some("LM Studio".into()),
    });
    places.save(&rig.root.join("data")).unwrap();
    let entries = chat(&rig, None);
    assert_eq!(entries.len(), 5);
    let mine = find(&entries, "Mine-Q4");
    assert_eq!(
        (mine.availability.clone(), mine.engine_id.as_deref()),
        (Availability::Ready, Some("Mine-Q4"))
    );
    let theirs = find(&entries, "found:Theirs-Q8");
    assert_eq!(theirs.engine_id.as_deref(), Some("Theirs-Q8"));
    assert_eq!(
        theirs.place.as_ref().unwrap().found_in.as_deref(),
        Some("LM Studio")
    );
    assert_eq!(entries.iter().filter(|e| e.name == "Theirs-Q8").count(), 1);
}

#[test]
fn the_list_puts_ready_first_then_suggested_then_the_rest() {
    let rig = rig();
    sized_file(&rig.root.join("models/Small.gguf"), 1000);
    sized_file(&rig.root.join("models/Alpha.gguf"), 10);
    // 24 GB: Large and the next smaller one (Medium) are suggested.
    let ids: Vec<_> = chat(&rig, Some(24000)).into_iter().map(|e| e.id).collect();
    assert_eq!(ids, ["Alpha", "small", "large", "medium"]);
    // Unknown memory: only the smallest starter.
    let entries = chat(&rig, None);
    assert_eq!(
        entries
            .iter()
            .filter(|e| e.suggested)
            .map(|e| e.id.as_str())
            .collect::<Vec<_>>(),
        ["small"]
    );
    // 13 GB: Medium and Small.
    let entries = chat(&rig, Some(13000));
    assert!(find(&entries, "medium").suggested && find(&entries, "small").suggested);
    assert!(!find(&entries, "large").suggested);
}

#[test]
fn list_report_returns_the_memory_used_for_model_suggestions() {
    let rig = rig();
    let report = rig
        .hub
        .list_report_with(Some(Kind::Chat), &starters(), Some(16_376));
    assert_eq!(report.gpu_vram_mib, Some(16_376));
    assert!(find(&report.models, "medium").suggested);
    assert_eq!(find(&report.models, "medium").min_vram_mib, Some(12_000));
    assert!(!find(&report.models, "large").suggested);

    let value = serde_json::to_value(&report).unwrap();
    assert_eq!(value["gpu_vram_mib"], 16_376);
    let medium = value["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|model| model["id"] == "medium")
        .unwrap();
    assert_eq!(medium["suggested"], true);
    assert_eq!(medium["min_vram_mib"], 12_000);

    let unknown = rig
        .hub
        .list_report_with(Some(Kind::Chat), &starters(), None);
    assert!(serde_json::to_value(unknown).unwrap()["gpu_vram_mib"].is_null());
}

#[test]
fn a_kind_filter_leaves_out_the_other_kinds() {
    let rig = rig();
    let entries = rig.hub.list_with(Some(Kind::Image), &starters(), None);
    assert!(entries.iter().all(|e| e.kind == Kind::Image));
    let chat = rig.hub.list_with(Some(Kind::Chat), &starters(), None);
    assert!(chat.iter().all(|e| e.kind == Kind::Chat));
}

#[test]
fn rescan_registers_a_folder_the_user_adds_and_the_list_then_shows_it_ready() {
    let rig = rig();
    let folder = rig.root.join("other");
    let body = b"pretend weights";
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("Tiny.gguf"), body).unwrap();
    sized_file(&folder.join("Unlisted-Q4.gguf"), 60 * 1024 * 1024);
    let mut tiny = starter("tiny", "Tiny", body.len() as u64, 1);
    tiny.sha256 = slimllm_core::download::hash_file(&folder.join("Tiny.gguf")).unwrap();
    let list = vec![tiny];

    let counts = rig
        .hub
        .rescan_with(Some(folder.clone()), &list, &Cancel::new())
        .unwrap();
    assert!(counts.matched >= 1 && counts.found_chat >= 1);
    let entries = rig.hub.list_with(Some(Kind::Chat), &list, None);
    let tiny = find(&entries, "tiny");
    assert_eq!(tiny.availability, Availability::Ready);
    assert_eq!(tiny.place.as_ref().unwrap().path, folder.join("Tiny.gguf"));
    assert_eq!(
        tiny.place.as_ref().unwrap().found_in.as_deref(),
        Some("Added folder")
    );
    assert_eq!(
        find(&entries, "found:Unlisted-Q4").availability,
        Availability::Ready
    );
    // The folder was saved in the configuration and the hashes were remembered.
    let saved = std::fs::read_to_string(rig.root.join("cfg/config.toml")).unwrap();
    assert!(saved.contains("extra_folders"));
    assert!(rig.root.join("data/model_hashes.tsv").is_file());
    // A second scan changes nothing and still lists the file once.
    rig.hub.rescan_with(None, &list, &Cancel::new()).unwrap();
    let again = rig.hub.list_with(Some(Kind::Chat), &list, None);
    assert_eq!(again.iter().filter(|e| e.name == "Unlisted-Q4").count(), 1);
}

#[cfg(feature = "audio")]
#[test]
fn the_audio_part_lists_the_catalog_with_one_suggestion() {
    let rig = rig();
    let entries = rig.hub.list_with(Some(Kind::Audio), &starters(), None);
    assert!(entries.iter().all(|e| e.kind == Kind::Audio));
    assert_eq!(entries.iter().filter(|e| e.suggested).count(), 1);
}

#[cfg(feature = "voice")]
#[test]
fn the_voice_part_suggests_what_voice_cannot_run_without() {
    let rig = rig();
    let entries = rig.hub.list_with(Some(Kind::Voice), &starters(), None);
    let suggested: Vec<_> = entries
        .iter()
        .filter(|e| e.suggested)
        .map(|e| e.id.as_str())
        .collect();
    assert_eq!(suggested.len(), 3);
    assert!(suggested.contains(&"pocket-tts"));
}
