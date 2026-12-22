//! Shared by the Images tool tests: a server with the fake picture engine, and calls to it.
#![allow(dead_code)] // each test file uses its own part

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::service::RunningService;
use rmcp::{ClientHandler, ServiceExt as _};
use serde_json::{Value, json};
use slimllm_core::client::ClientSettings;
use slimllm_core::config::Config;
use slimllm_core::paths::AppPaths;
use slimllm_image::fakes::{FakeEngine, fake_images_improve};
use slimllm_mcp::{ServerContext, SlimServer};

#[derive(Clone, Default)]
pub struct Client;

impl ClientHandler for Client {}

pub struct Setup {
    pub _tmp: tempfile::TempDir,
    pub client: RunningService<rmcp::RoleClient, Client>,
    pub paths: AppPaths,
}

pub async fn setup(engine: FakeEngine) -> Setup {
    // Nothing listens on port 1: no chat engine.
    setup_at(engine, "http://127.0.0.1:1").await
}

/// Like [`setup`], with the chat engine at `base_url`.
#[allow(dead_code)]
pub async fn setup_at(engine: FakeEngine, base_url: &str) -> Setup {
    let there = Arc::new(AtomicBool::new(true));
    setup_with(engine, base_url, there).await
}

/// Like [`setup_at`]; the Improve model is downloaded only while `there` is true.
pub async fn setup_with(engine: FakeEngine, base_url: &str, there: Arc<AtomicBool>) -> Setup {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    let paths = AppPaths::from_roots(tmp.path().join("config"), data, None);
    let rt = tokio::runtime::Handle::current();
    let images = fake_images_improve(&rt, paths.clone(), engine, there, 24000);
    let mut config = Config::default();
    config.images.enabled = true;
    let server = SlimServer::new_with_images(
        ServerContext {
            config,
            config_path: None,
            paths: paths.clone(),
            client: ClientSettings {
                base_url: base_url.into(),
                api_key: None,
                model: None,
            },
            exe: "slimllm-images-test".into(),
        },
        std::sync::Arc::new(images),
    )
    .unwrap();
    let (server_io, client_io) = tokio::io::duplex(128 * 1024);
    tokio::spawn(async move {
        let running = server.serve(server_io).await.unwrap();
        let _ = running.waiting().await;
    });
    Setup {
        _tmp: tmp,
        client: Client.serve(client_io).await.unwrap(),
        paths,
    }
}

pub async fn call(s: &Setup, name: &str, args: Value) -> CallToolResult {
    let mut request = CallToolRequestParams::new(name.to_owned());
    if let Value::Object(args) = args {
        request = request.with_arguments(args);
    }
    s.client.call_tool(request).await.unwrap()
}

pub fn ok(result: CallToolResult) -> Value {
    assert_eq!(result.is_error, Some(false), "{result:?}");
    result.structured_content.unwrap_or_default()
}

pub fn error_text(result: CallToolResult) -> String {
    assert_eq!(result.is_error, Some(true), "{result:?}");
    result
        .content
        .iter()
        .filter_map(|c| c.as_text().map(|t| t.text.clone()))
        .collect()
}

/// Waits for the work to end and returns the status.
pub async fn finish(s: &Setup) -> Value {
    for _ in 0..50 {
        let status = ok(call(s, "image_status", json!({"wait_seconds": 20})).await);
        if status["state"] == "idle" && status["last"]["status"] == "done" {
            return status;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("picture did not finish");
}

pub async fn made(s: &Setup, prompt: &str) -> Value {
    let started = ok(call(s, "image_create", json!({"prompt": prompt})).await);
    finish(s).await;
    started
}
