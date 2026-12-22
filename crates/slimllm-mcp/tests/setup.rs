//! setup_status, setup_install and setup_cancel through the MCP protocol (task 18.1, Rule 17).
//! Nothing is downloaded here: the download itself is tested in slimllm-core
//! (`install_downloads_checks_unpacks_and_falls_back_to_a_copy`) against a local server.

use serde_json::json;
use slimllm_core::config::Config;
mod common;
use common::{call, setup};

#[tokio::test]
async fn setup_status_names_what_is_missing_and_the_starter_models() {
    let mut config = Config::default();
    config.engine.command = std::env::temp_dir()
        .join("slimllm-no-such-folder")
        .join("llama-server.exe");
    let fixture = setup(config).await;
    let result = call(&fixture, "setup_status", json!({})).await;
    assert_eq!(result.is_error, Some(false), "{:?}", result.content);
    let data = result.structured_content.unwrap();
    assert_eq!(data["status"]["engine"], "missing");
    assert_eq!(data["status"]["needs_setup"], true);
    assert_eq!(data["running"], false);
    let ids: Vec<&str> = data["models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids[..3], ["small", "medium", "large"]);
    assert_eq!(ids.len(), slimllm_core::setup::parts().models.len());
    assert!(ids.contains(&data["recommended_model"].as_str().unwrap()));
}

#[tokio::test]
async fn setup_install_refuses_unknown_models_and_does_nothing_when_asked_for_nothing() {
    let fixture = setup(Config::default()).await;
    let unknown = call(&fixture, "setup_install", json!({"model": "huge"})).await;
    assert_eq!(unknown.is_error, Some(true));
    assert!(format!("{:?}", unknown.content).contains("huge"));

    let nothing = call(
        &fixture,
        "setup_install",
        json!({"engine": false, "model": "none"}),
    )
    .await;
    assert_eq!(nothing.is_error, Some(false), "{:?}", nothing.content);
    assert!(format!("{:?}", nothing.content).contains("Nothing to download"));

    let cancel = call(&fixture, "setup_cancel", json!({})).await;
    assert_eq!(cancel.is_error, Some(false));
    assert_eq!(cancel.structured_content.unwrap()["stopping"], false);
    assert!(format!("{:?}", cancel.content).contains("No setup download is running"));
}

/// Task 18.5: Audio's graphics card libraries are part of setup_status and setup_install.
/// Already installed here, so asking for them downloads nothing.
#[tokio::test]
async fn setup_reports_audio_gpu_libraries_and_skips_installed_ones() {
    let fixture = setup(Config::default()).await;
    let parts = slimllm_core::setup::parts();
    let dir = slimllm_core::setup::cuda_dir(&fixture._tmp.path().join("data"), parts);
    std::fs::create_dir_all(&dir).unwrap();
    for file in parts
        .cuda
        .files
        .iter()
        .map(String::as_str)
        .chain([slimllm_core::setup::STAMP])
    {
        std::fs::write(dir.join(file), "x").unwrap();
    }
    let status = call(&fixture, "setup_status", json!({})).await;
    let data = status.structured_content.unwrap();
    let info = &data["status"]["audio_gpu"];
    #[cfg(target_os = "macos")]
    {
        assert_eq!(info["source"], "found");
        assert_eq!(info["version"], "Metal");
        assert_eq!(info["download_available"], false);
    }
    #[cfg(not(target_os = "macos"))]
    {
        assert_eq!(info["source"], "installed");
        assert_eq!(info["version"], parts.cuda.version);
    }
    assert_eq!(data["status"]["audio_gpu"]["download_bytes"], 0);

    let install = call(
        &fixture,
        "setup_install",
        json!({"engine": false, "model": "none", "audio_gpu": true}),
    )
    .await;
    assert_eq!(install.is_error, Some(false), "{:?}", install.content);
    assert_eq!(install.structured_content.unwrap()["audio_gpu"], false);
    assert!(format!("{:?}", install.content).contains("Nothing to download"));
}

/// Task 19.47: the picture engine is part of setup_status and setup_install. Without the flag
/// nothing starts; with it a download job starts (stopped again at once: nothing is fetched).
#[tokio::test]
async fn setup_reports_the_image_engine_and_downloads_it_only_when_asked() {
    let fixture = setup(Config::default()).await;
    let status = call(&fixture, "setup_status", json!({})).await;
    let data = status.structured_content.unwrap();
    assert_eq!(data["image_engine"]["installed"], false);
    let available = cfg!(any(
        windows,
        all(target_os = "macos", target_arch = "aarch64")
    ));
    assert_eq!(data["image_engine"]["available"], available);
    assert!(data["image_engine"]["ready"].is_object() || data["image_engine"]["ready"].is_null());

    let without = call(
        &fixture,
        "setup_install",
        json!({"engine": false, "model": "none"}),
    )
    .await;
    assert_eq!(without.is_error, Some(false), "{:?}", without.content);
    let without = without.structured_content.unwrap();
    assert_eq!(without["image_engine"], false);
    assert!(format!("{without}").contains("status"));
    assert_eq!(
        call(&fixture, "setup_status", json!({}))
            .await
            .structured_content
            .unwrap()["running"],
        false
    );

    let with = call(
        &fixture,
        "setup_install",
        json!({"engine": false, "model": "none", "image_engine": true}),
    )
    .await;
    if available {
        assert_eq!(with.is_error, Some(false), "{:?}", with.content);
        let with = with.structured_content.unwrap();
        assert_eq!(with["image_engine"], true);
        let bytes = if cfg!(windows) {
            441_745_528
        } else {
            48_482_591
        };
        assert_eq!(with["bytes"], bytes);
        let running = call(&fixture, "setup_status", json!({}))
            .await
            .structured_content
            .unwrap();
        assert_eq!(running["running"], true);
        call(&fixture, "setup_cancel", json!({})).await;
    } else {
        assert_eq!(with.is_error, Some(true));
    }
}
