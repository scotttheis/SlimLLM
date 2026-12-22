//! The Output folder, delete and clear_all through MCP, with the fake picture engine.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use slimllm_image::fakes::FakeEngine;

mod images_support;
use images_support::{Setup, call, error_text, made, ok, setup};

const NO_OUTPUT: &str = "Pick an Output folder first (image_output set).";

fn pictures(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).unwrap();
    entries.map(|e| e.unwrap().path()).collect()
}

async fn pick(s: &Setup) -> (PathBuf, Value) {
    let folder = s._tmp.path().join("kept");
    let v = ok(call(
        s,
        "image_output",
        json!({"action": "set", "folder": folder.to_string_lossy()}),
    )
    .await);
    (folder, v)
}

async fn conversations(s: &Setup) -> usize {
    let list = ok(call(s, "image_list", json!({})).await);
    list["conversations"].as_array().unwrap().len()
}

#[tokio::test]
async fn output_get_set_and_copy() {
    let s = setup(FakeEngine::new()).await;
    made(&s, "a fox").await;
    let before = ok(call(&s, "image_output", json!({"action": "get"})).await);
    assert_eq!(before, json!({"folder": null, "missing": 1}));
    let refused = error_text(call(&s, "image_output", json!({"action": "copy"})).await);
    assert_eq!(refused, NO_OUTPUT);
    let none = error_text(call(&s, "image_output", json!({"action": "set"})).await);
    assert!(none.contains("folder"), "{none}");
    let relative = error_text(
        call(
            &s,
            "image_output",
            json!({"action": "set", "folder": "pictures"}),
        )
        .await,
    );
    assert!(relative.contains("full path"), "{relative}");

    let (folder, set) = pick(&s).await;
    assert_eq!(set["folder"], folder.to_string_lossy().as_ref());
    assert_eq!((&set["copied"], &set["failed"]), (&json!(1), &json!(0)));
    let files = pictures(&folder);
    assert_eq!(files.len(), 1, "{files:?}");
    let after = ok(call(&s, "image_output", json!({"action": "get"})).await);
    assert_eq!(after["missing"], 0);

    std::fs::remove_file(&files[0]).unwrap();
    let gone = ok(call(&s, "image_output", json!({"action": "get"})).await);
    assert_eq!(gone["missing"], 1);
    let copy = ok(call(&s, "image_output", json!({"action": "copy"})).await);
    assert_eq!(copy["copied"], 1);
    assert_eq!(pictures(&folder).len(), 1);
}

#[tokio::test]
async fn delete_and_clear_all_are_refused_without_confirm_or_folder() {
    let s = setup(FakeEngine::new()).await;
    let a = made(&s, "a fox").await;
    let c = a["conversation"].clone();
    for (args, want) in [
        (
            json!({"conversation": c, "action": "delete"}),
            "Say confirm: true to delete this conversation.",
        ),
        (
            json!({"action": "clear_all"}),
            "Say confirm: true to delete every conversation.",
        ),
        (
            json!({"conversation": c, "action": "delete", "confirm": true}),
            NO_OUTPUT,
        ),
        (json!({"action": "clear_all", "confirm": true}), NO_OUTPUT),
        (
            json!({"action": "delete", "confirm": true}),
            "Give the conversation to delete.",
        ),
        (
            json!({"action": "rename", "title": "x"}),
            "Give the conversation to rename.",
        ),
        (
            json!({"conversation": c, "action": "clear_all", "confirm": true}),
            "clear_all deletes every conversation: leave `conversation` out.",
        ),
    ] {
        let text = error_text(call(&s, "image_manage", args.clone()).await);
        assert_eq!(text, want, "{args}");
    }
    assert_eq!(conversations(&s).await, 1);
}

#[tokio::test]
async fn rename_then_delete_keeps_the_picture() {
    let s = setup(FakeEngine::new()).await;
    let (folder, _) = pick(&s).await;
    let a = made(&s, "a fox").await;
    let c = a["conversation"].clone();
    // The worker copies a finished picture by itself.
    let renamed = ok(call(
        &s,
        "image_manage",
        json!({"conversation": c, "action": "rename", "title": "Foxes"}),
    )
    .await);
    assert_eq!(renamed["ok"], true);
    let got = ok(call(&s, "image_get", json!({"conversation": c})).await);
    assert_eq!(got["title"], "Foxes");
    let no_title = error_text(
        call(
            &s,
            "image_manage",
            json!({"conversation": c, "action": "rename"}),
        )
        .await,
    );
    assert!(no_title.contains("title"), "{no_title}");

    let file = PathBuf::from(got["turns"][0]["result"].as_str().unwrap());
    assert!(file.is_file());
    ok(call(
        &s,
        "image_manage",
        json!({"conversation": c, "action": "delete", "confirm": true}),
    )
    .await);
    assert!(!file.exists());
    assert_eq!(conversations(&s).await, 0);
    assert_eq!(pictures(&folder).len(), 1);
}

#[tokio::test]
async fn clear_all_deletes_everything_and_keeps_the_pictures() {
    let s = setup(FakeEngine::new()).await;
    made(&s, "first fox").await;
    made(&s, "second fox").await;
    let (folder, _) = pick(&s).await;
    let v = ok(call(
        &s,
        "image_manage",
        json!({"action": "clear_all", "confirm": true}),
    )
    .await);
    assert_eq!(v["deleted"], 2, "{v}");
    assert_eq!(
        (&v["kept_busy"], &v["kept_uncopied"]),
        (&json!(0), &json!(0))
    );
    assert_eq!(v["message"], "Deleted 2 conversations.");
    assert_eq!(conversations(&s).await, 0);
    assert_eq!(pictures(&folder).len(), 2);
}

#[tokio::test]
async fn local_image_model_is_listed_and_can_be_switched_back() {
    let s = setup(FakeEngine::new()).await;
    let folder = s._tmp.path().join("Local Flux");
    std::fs::create_dir(&folder).unwrap();
    for file in [
        "flux-2-klein-4b-Q4_0.gguf",
        "Qwen3-4B-Q4_K_M.gguf",
        "flux2-vae.safetensors",
    ] {
        std::fs::write(folder.join(file), b"weights fixture").unwrap();
    }
    let before = ok(call(&s, "image_models", json!({})).await);
    let default = before["selected"].clone();
    let added = ok(call(&s, "image_select_model", json!({"folder": folder})).await);
    let id = added["selected"].as_str().unwrap();
    assert!(id.starts_with("local-image-"));
    let after = ok(call(&s, "image_models", json!({})).await);
    assert_eq!(after["selected"], id);
    let local = after["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|model| model["id"] == id)
        .expect("the local model is listed");
    assert_eq!(local["name"], "Local Flux");
    assert_eq!(local["ready"], true);
    let switched = ok(call(&s, "image_select_model", json!({"id": default})).await);
    assert_eq!(switched["selected"], default);
}
