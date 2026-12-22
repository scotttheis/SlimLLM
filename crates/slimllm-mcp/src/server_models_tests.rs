//! The two download refusals (hub vs setup_install / Audio) and the token never being echoed.

use rmcp::model::CallToolResult;
use slimllm_core::client::ClientSettings;
use slimllm_core::config::Config;
use slimllm_core::paths::AppPaths;

use super::*;
use crate::server::ServerContext;
use crate::server_setup::SetupInstallParams;

fn server(dir: &std::path::Path) -> SlimServer {
    let models = dir.join("models");
    std::fs::create_dir_all(&models).unwrap();
    let mut config = Config::default();
    config.paths.data_dir = Some(dir.join("data"));
    config.engine.models_dir = Some(models.clone());
    let paths = AppPaths::from_roots(dir.join("config"), dir.join("data"), Some(models));
    SlimServer::new(ServerContext {
        config,
        config_path: None,
        paths,
        client: ClientSettings {
            base_url: "http://127.0.0.1:9".into(),
            api_key: None,
            model: None,
        },
        exe: "slimllm-not-used-here".into(),
    })
    .unwrap()
}

fn text(result: &CallToolResult) -> String {
    format!("{:?}", result.content)
}

#[tokio::test]
async fn models_get_refuses_a_model_setup_install_is_downloading() {
    let dir = tempfile::tempdir().unwrap();
    let server = server(dir.path());
    crate::server_setup::pretend_downloading(&server.setup, "small");
    let result = server
        .models_get(Parameters(ModelIdParams { id: "small".into() }))
        .await;
    assert_eq!(result.is_error, Some(true));
    assert!(text(&result).contains("already downloading"), "{result:?}");
}

#[tokio::test]
async fn setup_install_refuses_a_model_the_hub_is_downloading() {
    let dir = tempfile::tempdir().unwrap();
    let server = server(dir.path());
    server.hub.mark_downloading("small");
    let result = server
        .setup_install(Parameters(SetupInstallParams {
            engine: Some(false),
            model: Some("small".into()),
            audio_gpu: Some(false),
            image_engine: None,
        }))
        .await;
    assert_eq!(result.is_error, Some(true));
    assert!(text(&result).contains("models_get"), "{result:?}");
    let again = server
        .models_get(Parameters(ModelIdParams { id: "small".into() }))
        .await;
    assert_eq!(again.is_error, Some(true));
    let status = server
        .models_get_status(Parameters(ModelStatusParams { id: None }))
        .await;
    assert_eq!(
        status.structured_content.unwrap()["downloads"][0]["id"],
        "small"
    );
}

#[test]
fn the_token_is_not_in_the_debug_text() {
    let params = HfConnectParams {
        token: "hf_secret_value".into(),
    };
    assert!(!format!("{params:?}").contains("secret"));
}
