use std::fs;

use serde_json::json;

use super::{
    ModelEntry, is_chat_model_file, nested_models, parse_router_models, scan_models_dir, split_part,
};

fn entry(id: &str, size: u64) -> ModelEntry {
    ModelEntry {
        id: id.into(),
        status: None,
        size_bytes: Some(size),
    }
}

#[test]
fn scan_lists_files_folders_and_first_split_part() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("b model.Q4.gguf"), [0; 3]).unwrap();
    fs::write(dir.join("A.GGUF"), [0; 2]).unwrap();
    fs::write(dir.join("notes.txt"), "x").unwrap();
    fs::write(dir.join("big-00001-of-00002.gguf"), [0; 5]).unwrap();
    fs::write(dir.join("big-00002-of-00002.gguf"), [0; 7]).unwrap();
    fs::create_dir(dir.join("vision")).unwrap();
    fs::write(dir.join("vision").join("vision.gguf"), [0; 4]).unwrap();
    fs::write(dir.join("vision").join("mmproj-F16.gguf"), [0; 1]).unwrap();
    fs::create_dir(dir.join("empty")).unwrap();

    assert_eq!(
        scan_models_dir(dir).unwrap(),
        [
            entry("A", 2),
            entry("b model.Q4", 3),
            entry("big-00001-of-00002", 12),
            entry("vision", 5),
        ]
    );
}

#[test]
fn nested_models_are_found_in_deep_and_shared_folders() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("top.gguf"), [0; 1]).unwrap();
    let single = dir.join("single");
    fs::create_dir_all(&single).unwrap();
    fs::write(single.join("one.gguf"), [0; 1]).unwrap();
    let shared = dir.join(".Other");
    let deeper = shared.join("deep").join("deeper");
    fs::create_dir_all(&deeper).unwrap();
    fs::write(shared.join("a.gguf"), [0; 2]).unwrap();
    fs::write(shared.join("b.gguf"), [0; 3]).unwrap();
    fs::write(shared.join("mmproj-x.gguf"), [0; 1]).unwrap();
    fs::write(deeper.join("c-00001-of-00002.gguf"), [0; 4]).unwrap();
    fs::write(deeper.join("c-00002-of-00002.gguf"), [0; 4]).unwrap();

    let found: Vec<(String, u64)> = nested_models(dir)
        .into_iter()
        .map(|m| (m.id, m.size_bytes))
        .collect();
    assert_eq!(
        found,
        [
            ("a".to_owned(), 2),
            ("b".to_owned(), 3),
            ("c-00001-of-00002".to_owned(), 8),
        ]
    );
    let listed: Vec<String> = scan_models_dir(dir)
        .unwrap()
        .into_iter()
        .map(|m| m.id)
        .collect();
    assert!(listed.contains(&"c-00001-of-00002".to_owned()));
    assert!(listed.contains(&"single".to_owned()));
}

/// A GGUF header whose first key is `general.architecture = arch`.
fn gguf_with_arch(arch: &str) -> Vec<u8> {
    let mut bytes = b"GGUF".to_vec();
    bytes.extend(3u32.to_le_bytes());
    bytes.extend(0u64.to_le_bytes());
    bytes.extend(1u64.to_le_bytes());
    for (i, text) in ["general.architecture", arch].iter().enumerate() {
        bytes.extend((text.len() as u64).to_le_bytes());
        bytes.extend(text.as_bytes());
        if i == 0 {
            bytes.extend(8u32.to_le_bytes());
        }
    }
    bytes
}

#[test]
fn image_models_and_multi_model_folders_are_not_listed() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("chat.gguf"), gguf_with_arch("llama")).unwrap();
    fs::write(dir.join("flux-top.gguf"), gguf_with_arch("flux")).unwrap();
    let shared = dir.join(".Other");
    fs::create_dir(&shared).unwrap();
    fs::write(shared.join("a.gguf"), gguf_with_arch("qwen3")).unwrap();
    fs::write(shared.join("flux-schnell.gguf"), gguf_with_arch("flux")).unwrap();
    let image = dir.join("image-only");
    fs::create_dir(&image).unwrap();
    fs::write(image.join("img.gguf"), gguf_with_arch("sdxl")).unwrap();
    let projector = dir.join("projector-only");
    fs::create_dir(&projector).unwrap();
    fs::write(projector.join("mmproj-F16.gguf"), gguf_with_arch("clip")).unwrap();

    let listed: Vec<String> = scan_models_dir(dir)
        .unwrap()
        .into_iter()
        .map(|m| m.id)
        .collect();
    assert_eq!(listed, ["a", "chat"]);
    assert!(is_chat_model_file(&dir.join("chat.gguf")));
    assert!(!is_chat_model_file(&dir.join("flux-top.gguf")));
    fs::write(dir.join("bundle.gguf"), gguf_with_arch("qwen_image21")).unwrap();
    assert!(!is_chat_model_file(&dir.join("bundle.gguf")));
}

#[test]
fn router_hides_image_models_and_multi_model_folders() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    let multi = dir.join("multi");
    fs::create_dir(&multi).unwrap();
    fs::write(multi.join("a.gguf"), gguf_with_arch("llama")).unwrap();
    fs::write(multi.join("b.gguf"), gguf_with_arch("llama")).unwrap();
    let single = dir.join("single");
    fs::create_dir(&single).unwrap();
    fs::write(single.join("one.gguf"), gguf_with_arch("llama")).unwrap();
    fs::write(single.join("mmproj-x.gguf"), gguf_with_arch("clip")).unwrap();
    fs::write(dir.join("flux.gguf"), gguf_with_arch("flux")).unwrap();
    let entry = |id: &str, file: &std::path::Path| {
        json!({"id": id, "status": {"value": "unloaded",
            "args": ["llama-server.exe", "--alias", id, "--model", file.to_str().unwrap()]}})
    };
    let body = json!({"data": [
        entry("multi", &multi.join("b.gguf")),
        entry("a", &multi.join("a.gguf")),
        entry("single", &single.join("one.gguf")),
        entry("flux", &dir.join("flux.gguf")),
        {"id": "profile-without-args"}
    ]});
    let ids: Vec<String> = parse_router_models(&body)
        .into_iter()
        .map(|m| m.id)
        .collect();
    assert_eq!(ids, ["a", "single", "profile-without-args"]);
}

#[test]
fn missing_folder_is_a_clear_error() {
    let tmp = tempfile::tempdir().unwrap();
    let error = scan_models_dir(&tmp.path().join("nope")).unwrap_err();
    assert!(error.to_string().contains("cannot read models folder"));
}

#[test]
fn split_names() {
    assert_eq!(split_part("m-00002-of-00006"), Some(("m", "00002")));
    assert_eq!(split_part("model-Q4"), None);
    assert_eq!(split_part("a-b-of-c"), None);
}

#[test]
fn router_body_is_parsed() {
    let body = json!({"data": [
        {"id": "a", "status": {"value": "loaded", "args": []}},
        {"id": "b"},
        {"no_id": true}
    ]});
    let models = parse_router_models(&body);
    assert_eq!(models.len(), 2);
    assert_eq!(models[0].status.as_deref(), Some("loaded"));
    assert_eq!(models[1].status, None);
}

fn paths_for(root: &std::path::Path) -> crate::paths::AppPaths {
    crate::paths::AppPaths::from_roots(
        root.join("cfg"),
        root.join("data"),
        Some(root.join("models")),
    )
}

#[test]
fn chat_models_adds_registered_files_and_handles_a_missing_folder() {
    use crate::models::Kind;
    use crate::models::places::{PlaceEntry, Places};
    let tmp = tempfile::tempdir().unwrap();
    let paths = paths_for(tmp.path());
    assert!(super::chat_models(&paths).is_empty());

    fs::create_dir_all(paths.models_dir()).unwrap();
    fs::write(paths.models_dir().join("own.gguf"), [0; 2]).unwrap();
    let file = tmp.path().join("lm").join("zeta.gguf");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, [0; 5]).unwrap();
    let mut places = Places::default();
    places.set(PlaceEntry {
        id: "found:zeta".to_owned(),
        kind: Kind::Chat,
        path: file,
        found_in: None,
    });
    places.save(paths.data_dir()).unwrap();
    assert_eq!(
        super::chat_models(&paths),
        [entry("own", 2), entry("zeta", 5)]
    );
}

#[tokio::test]
async fn engine_off_list_counts_a_found_file() {
    use crate::models::Kind;
    use crate::models::places::{PlaceEntry, Places};
    let tmp = tempfile::tempdir().unwrap();
    let paths = paths_for(tmp.path());
    let file = tmp.path().join("lm").join("zeta.gguf");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, [0; 5]).unwrap();
    let mut places = Places::default();
    places.set(PlaceEntry {
        id: "found:zeta".to_owned(),
        kind: Kind::Chat,
        path: file,
        found_in: None,
    });
    places.save(paths.data_dir()).unwrap();
    let list = crate::engine::control::list_models(&paths).await.unwrap();
    assert!(!list.engine_running);
    assert_eq!(list.models, [entry("zeta", 5)]);
}

#[test]
fn find_model_file_gives_the_engine_id() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(dir.join("Top.gguf"), [0; 1]).unwrap();
    fs::create_dir_all(dir.join("folder one")).unwrap();
    fs::write(dir.join("folder one").join("Inner-Q4.gguf"), [0; 1]).unwrap();
    fs::create_dir_all(dir.join("shared")).unwrap();
    fs::write(dir.join("shared").join("a.gguf"), [0; 1]).unwrap();
    fs::write(dir.join("shared").join("b.gguf"), [0; 1]).unwrap();
    fs::create_dir_all(dir.join("x").join("y")).unwrap();
    fs::write(dir.join("x").join("y").join("deep.gguf"), [0; 1]).unwrap();

    let id = |name: &str| super::find_model_file(dir, name).map(|(id, _)| id);
    assert_eq!(id("top.GGUF").as_deref(), Some("Top"));
    assert_eq!(id("Inner-Q4.gguf").as_deref(), Some("folder one"));
    assert_eq!(id("a.gguf").as_deref(), Some("a"));
    assert_eq!(id("deep.gguf").as_deref(), Some("deep"));
    assert_eq!(id("none.gguf"), None);
}

#[test]
fn a_same_named_file_of_another_size_does_not_hide_the_right_one() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    for (folder, size) in [("Chat", 1), ("Vision", 2)] {
        fs::create_dir_all(dir.join(folder)).unwrap();
        fs::write(dir.join(folder).join("same.gguf"), vec![0; size]).unwrap();
    }
    let found = super::find_model_file_where(dir, "same.gguf", |p| {
        fs::metadata(p).is_ok_and(|m| m.len() == 2)
    });
    assert_eq!(found.map(|(id, _)| id).as_deref(), Some("Vision"));
}
