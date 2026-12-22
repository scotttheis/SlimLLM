//! `rmcp` client against the independent `mock-mcp` server: start, initialize, list tools.

use rmcp::ServiceExt as _;
use rmcp::model::{ClientConfig, Implementation};
use rmcp::transport::TokioChildProcess;
use slimllm_mcp::PROTOCOL_VERSION;

#[tokio::test]
async fn initializes_and_lists_mock_tools() {
    let transport = TokioChildProcess::new(tokio::process::Command::new(
        mock_engine::binaries::mock_mcp(),
    ))
    .unwrap();
    let mut info = ClientConfig::default();
    info.protocol_version = PROTOCOL_VERSION;
    info.client_info = Implementation::new("slimllm-test", "0.1.0");
    let client = info.serve(transport).await.unwrap();

    let server = client.peer_info().unwrap();
    assert_eq!(server.protocol_version, PROTOCOL_VERSION);
    assert_eq!(server.server_info.as_ref().unwrap().name, "mock-mcp");
    let tools = client.list_all_tools().await.unwrap();
    let names: Vec<&str> = tools.iter().map(|t| t.name.as_ref()).collect();
    assert_eq!(names, ["echo", "add", "slow", "fail"]);
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn reads_mock_resources_and_prompts() {
    use rmcp::model::{GetPromptRequestParams, ReadResourceRequestParams};
    let transport = TokioChildProcess::new(tokio::process::Command::new(
        mock_engine::binaries::mock_mcp(),
    ))
    .unwrap();
    let client = ClientConfig::default().serve(transport).await.unwrap();
    let read = client
        .read_resource(ReadResourceRequestParams::new("mock://hello"))
        .await
        .unwrap();
    assert_eq!(read.contents.len(), 1);
    let args = serde_json::json!({"name": "Ada"})
        .as_object()
        .unwrap()
        .clone();
    let prompt = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        client.get_prompt(GetPromptRequestParams::new("greet").with_arguments(args)),
    )
    .await
    .expect("get_prompt answers in time");
    let prompt = prompt.unwrap();
    assert_eq!(prompt.messages.len(), 1);
    client.cancel().await.unwrap();
}
