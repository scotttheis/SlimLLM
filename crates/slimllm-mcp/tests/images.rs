use std::time::Duration;

use serde_json::json;
use slimllm_image::fakes::FakeEngine;

mod images_support;
use images_support::{call, error_text, finish, made, ok, setup, setup_at};

#[tokio::test]
async fn create_edit_retry_and_status() {
    let s = setup(FakeEngine::new()).await;
    let first = ok(call(&s, "image_create", json!({"prompt": "a fox"})).await);
    assert_eq!(first["status"], "running");
    let status = finish(&s).await;
    assert_eq!(status["last"]["turn"], first["turn"]);
    if !status["plan"].is_null() {
        assert!(status["memory"]["vram_free_mib"].is_number());
    }
    let conversation = first["conversation"].clone();

    let edit = ok(call(
        &s,
        "image_edit",
        json!({"prompt": "make it blue", "conversation": conversation}),
    )
    .await);
    assert_eq!(edit["conversation"], conversation);
    assert_ne!(edit["turn"], first["turn"]);
    let status = finish(&s).await;
    assert_eq!(status["last"]["turn"], edit["turn"]);

    let retry = ok(call(
        &s,
        "image_retry",
        json!({"conversation": conversation, "turn": edit["turn"]}),
    )
    .await);
    assert_ne!(retry["turn"], edit["turn"]);
    let status = finish(&s).await;
    assert_eq!(status["last"]["turn"], retry["turn"]);
    let text = status.to_string();
    assert!(
        !text.contains("\"port\"") && !text.contains("\"key\""),
        "{text}"
    );
}

#[tokio::test]
async fn stop_and_busy() {
    let engine = FakeEngine::new()
        .steps(50)
        .step_delay(Duration::from_millis(100));
    let s = setup(engine).await;
    ok(call(&s, "image_create", json!({"prompt": "a fox"})).await);
    let busy = error_text(call(&s, "image_create", json!({"prompt": "another"})).await);
    assert!(
        busy.starts_with("A picture is already being made"),
        "{busy}"
    );
    let stopped = ok(call(&s, "image_stop", json!({})).await);
    assert_eq!(stopped["stopped"], true);
    let status = ok(call(&s, "image_status", json!({"wait_seconds": 20})).await);
    assert_eq!(status["state"], "idle");
    assert_eq!(status["last"]["status"], "stopped");
    let again = ok(call(&s, "image_stop", json!({})).await);
    assert_eq!(again["stopped"], false);
}

#[tokio::test]
async fn image_prompt_writes_with_the_model_or_keeps_the_request() {
    // Nothing listens on port 1: the person's own words come back.
    let s = setup(FakeEngine::new()).await;
    let down = ok(call(&s, "image_prompt", json!({"request": "a fox"})).await);
    assert_eq!(down["prompt"], "a fox");
    let named = json!({"request": "a fox", "model": "mock-model"});
    let down = ok(call(&s, "image_prompt", named.clone()).await);
    assert_eq!(down["prompt"], "a fox");
    let empty = error_text(call(&s, "image_prompt", json!({"request": " "})).await);
    assert_eq!(empty, "Say what the picture should show.");

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(mock_engine::serve_ready(listener, true));
    let s = setup_at(FakeEngine::new(), &url).await;
    let up = ok(call(&s, "image_prompt", named).await);
    assert_eq!(up["prompt"], "Hello from mock engine.");
}

#[tokio::test]
async fn bad_requests_are_plain_sentences() {
    let s = setup(FakeEngine::new()).await;
    let none = error_text(call(&s, "image_edit", json!({"prompt": "x"})).await);
    assert_eq!(none, "Give a conversation or at least one picture to edit.");
    let half = error_text(call(&s, "image_create", json!({"prompt": "x", "width": 512})).await);
    assert_eq!(half, "Give both width and height, or neither.");
    let relative = error_text(
        call(
            &s,
            "image_edit",
            json!({"prompt": "x", "pictures": ["nope.png"]}),
        )
        .await,
    );
    assert!(
        relative.contains("not an existing picture file"),
        "{relative}"
    );
    let secret = s.paths.data_dir().join("api_keys.txt");
    std::fs::write(&secret, "k").unwrap();
    let refused = error_text(
        call(
            &s,
            "image_edit",
            json!({"prompt": "x", "pictures": [secret.to_string_lossy()]}),
        )
        .await,
    );
    assert!(refused.contains("secret"), "{refused}");
}

#[tokio::test]
async fn release_returns_ok_and_lease_is_gone() {
    let s = setup(FakeEngine::new()).await;
    ok(call(&s, "image_create", json!({"prompt": "a fox"})).await);
    finish(&s).await;
    let released = ok(call(&s, "image_release", json!({})).await);
    assert_eq!(released["released"], true);
    assert!(!slimllm_core::engine::lease::lease_file(&s.paths).exists());
    let status = ok(call(&s, "image_status", json!({})).await);
    assert_eq!(status["holds_gpu"], false);
    assert!(status["plan"].is_null());
    assert!(status["memory"].is_null());
}

#[tokio::test]
async fn load_keeps_the_model_until_release() {
    let s = setup(FakeEngine::new()).await;
    let before = ok(call(&s, "image_status", json!({})).await);
    assert_eq!(before["loaded"], false);
    let loaded = ok(call(&s, "image_load", json!({})).await);
    assert_eq!(loaded["loaded"], true);
    let status = ok(call(&s, "image_status", json!({})).await);
    assert_eq!(status["loaded"], true);
    assert_eq!(status["holds_gpu"], true);
    assert_eq!(status["state"], "idle");
    ok(call(&s, "image_release", json!({})).await);
    let after = ok(call(&s, "image_status", json!({})).await);
    assert_eq!(after["loaded"], false);
    assert_eq!(after["holds_gpu"], false);
    assert!(!slimllm_core::engine::lease::lease_file(&s.paths).exists());
}

#[tokio::test]
async fn load_is_refused_while_audio_holds_the_card() {
    use slimllm_core::engine::lease::{self, Lease};
    let s = setup(FakeEngine::new()).await;
    lease::write_lease(&s.paths, &Lease::for_this_process("speech-model")).unwrap();
    let text = error_text(call(&s, "image_load", json!({})).await);
    assert!(text.contains("Audio"), "{text}");
    let status = ok(call(&s, "image_status", json!({})).await);
    assert_eq!(status["loaded"], false);
    assert_eq!(status["state"], "idle");
    assert!(lease::lease_file(&s.paths).exists(), "Audio keeps the card");
}

#[tokio::test]
async fn list_is_newest_first_and_honours_limit() {
    let s = setup(FakeEngine::new()).await;
    let a = made(&s, "first fox").await;
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let b = made(&s, "second fox").await;
    let all = ok(call(&s, "image_list", json!({})).await);
    let list = all["conversations"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0]["conversation"], b["conversation"]);
    assert_eq!(list[1]["conversation"], a["conversation"]);
    assert_eq!(list[0]["pictures"], 1);
    let one = ok(call(&s, "image_list", json!({"limit": 1})).await);
    assert_eq!(one["conversations"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn folder_returns_the_created_folder_without_opening_it() {
    let s = setup(FakeEngine::new()).await;
    let v = ok(call(&s, "image_folder", json!({})).await);
    assert_eq!(v["opened"], false);
    let folder = std::path::Path::new(v["path"].as_str().unwrap());
    assert!(folder.is_dir() && folder.is_absolute(), "{v}");
    assert!(folder.ends_with("conversations"), "{v}");
}

#[tokio::test]
async fn get_with_and_without_picture() {
    let s = setup(FakeEngine::new()).await;
    let a = made(&s, "a fox").await;
    let plain = call(&s, "image_get", json!({"conversation": a["conversation"]})).await;
    assert_eq!(plain.content.len(), 1, "{plain:?}");
    let v = ok(plain);
    assert_eq!(v["turns"][0]["status"], "done");
    assert_eq!(v["turns"][0]["prompt"], "a fox");
    let file = v["turns"][0]["result"].as_str().unwrap();
    assert!(std::path::Path::new(file).is_absolute());
    assert!(std::path::Path::new(file).is_file());

    let with = call(
        &s,
        "image_get",
        json!({"conversation": a["conversation"], "turn": a["turn"], "include_picture": true}),
    )
    .await;
    assert_eq!(with.is_error, Some(false));
    let block = with
        .content
        .iter()
        .find_map(|c| c.as_image())
        .expect("image block");
    assert_eq!(block.mime_type, "image/png");
    let bytes = slimllm_image::picture::from_base64(&block.data).expect("base64");
    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    let dim = |at: usize| u32::from_be_bytes(bytes[at..at + 4].try_into().unwrap());
    assert!(dim(16).max(dim(20)) <= 1024);
    let one = with.structured_content.unwrap();
    assert_eq!(one["turn"], a["turn"]);

    let nope = error_text(
        call(
            &s,
            "image_get",
            json!({"conversation": a["conversation"], "turn": "t9999"}),
        )
        .await,
    );
    assert!(nope.contains("no such turn"), "{nope}");
}

#[tokio::test]
async fn export_formats_and_overwrite() {
    let s = setup(FakeEngine::new()).await;
    let a = made(&s, "a fox").await;
    let dir = s._tmp.path().join("out");
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["a.png", "a.jpg"] {
        let path = dir.join(name);
        let v = ok(call(
            &s,
            "image_export",
            json!({"conversation": a["conversation"], "path": path.to_string_lossy()}),
        )
        .await);
        assert_eq!(v["bytes"], std::fs::metadata(&path).unwrap().len());
        assert_eq!(v["path"], path.to_string_lossy().as_ref());
    }
    let path = dir.join("a.png");
    let args = json!({"conversation": a["conversation"], "turn": a["turn"], "path": path.to_string_lossy()});
    let refused = error_text(call(&s, "image_export", args.clone()).await);
    assert_eq!(refused, "That file already exists.");
    let mut again = args;
    again["overwrite"] = json!(true);
    ok(call(&s, "image_export", again).await);
    let relative = error_text(
        call(
            &s,
            "image_export",
            json!({"conversation": a["conversation"], "path": "x.png"}),
        )
        .await,
    );
    assert!(relative.contains("full path"), "{relative}");
}

#[tokio::test]
async fn unknown_conversation_is_a_clear_error() {
    let s = setup(FakeEngine::new()).await;
    for (tool, args) in [
        ("image_get", json!({"conversation": "nope"})),
        (
            "image_manage",
            json!({"conversation": "nope", "action": "delete", "confirm": true}),
        ),
        (
            "image_manage",
            json!({"conversation": "nope", "action": "rename", "title": "x"}),
        ),
    ] {
        let text = error_text(call(&s, tool, args).await);
        assert!(!text.is_empty(), "{tool}");
    }
}

#[tokio::test]
async fn release_names_audio_when_audio_holds_the_card() {
    use slimllm_core::engine::lease::{Lease, Owner, claim_lease, read_lease};
    let s = setup(FakeEngine::new()).await;
    claim_lease(&s.paths, &Lease::new(Owner::Audio, "voice")).unwrap();
    let text = error_text(call(&s, "image_release", json!({"force": true})).await);
    assert!(text.contains("held by Audio"), "{text}");
    assert!(read_lease(&s.paths).is_some());
}

#[tokio::test]
async fn a_chat_remembers_until_a_new_one_or_fresh() {
    let s = setup(FakeEngine::new()).await;
    let first = ok(call(&s, "image_create", json!({"prompt": "a red apple"})).await);
    finish(&s).await;
    let conversation = first["conversation"].clone();
    let follow = ok(call(
        &s,
        "image_create",
        json!({"prompt": "make it green", "conversation": conversation}),
    )
    .await);
    assert_eq!(follow["conversation"], conversation);
    finish(&s).await;
    let fresh = ok(call(
        &s,
        "image_create",
        json!({"prompt": "a car", "conversation": conversation, "fresh": true}),
    )
    .await);
    finish(&s).await;
    let v = ok(call(&s, "image_get", json!({"conversation": conversation})).await);
    assert_eq!(v["turns"][1]["memory"], json!(["a red apple"]));
    assert!(v["turns"][1]["sent"].is_null());
    assert_eq!(v["turns"][2]["turn"], fresh["turn"]);
    assert_eq!(v["turns"][2]["memory"], json!([]));
    assert!(v["turns"][2]["sent"].is_null());

    let other = ok(call(&s, "image_create", json!({"prompt": "a dog"})).await);
    assert_ne!(other["conversation"], conversation);
    finish(&s).await;
    let v = ok(call(
        &s,
        "image_get",
        json!({"conversation": other["conversation"]}),
    )
    .await);
    assert_eq!(v["turns"][0]["memory"], json!([]));
}
