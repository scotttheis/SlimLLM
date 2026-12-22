use serde_json::json;

use super::*;

#[test]
fn sse_lines_survive_any_chunk_split() {
    let stream = "data: {\"a\":\"größe→\"}\r\n\r\n: comment\ndata:[DONE]\n\n";
    let bytes = stream.as_bytes();
    for split in 1..bytes.len() {
        let mut lines = SseLines::default();
        let mut out = lines.push(&bytes[..split]);
        out.extend(lines.push(&bytes[split..]));
        assert_eq!(out, ["{\"a\":\"größe→\"}", "[DONE]"], "split at {split}");
    }
}

#[test]
fn body_has_messages_model_stream_and_params() {
    let mut params = Map::new();
    params.insert("temperature".into(), json!(0.5));
    params.insert("stream".into(), json!(false));
    let request = ChatRequest {
        model: Some("m".into()),
        messages: vec![
            WireMessage::new("user", "hi"),
            WireMessage::new("assistant", "yo"),
        ],
        params,
    };
    assert_eq!(
        request.body(),
        json!({
            "model": "m", "stream": true, "temperature": 0.5,
            "messages": [{"role": "user", "content": "hi"}, {"role": "assistant", "content": "yo"}]
        })
    );
    let no_model = ChatRequest::default().body();
    assert!(no_model.get("model").is_none());
}

#[test]
fn default_model_prefers_the_loaded_one() {
    let entry = |id: &str, status: Option<&str>| ModelEntry {
        id: id.into(),
        status: status.map(Into::into),
        size_bytes: None,
    };
    assert_eq!(default_model(&[]), None);
    let models = [entry("a", Some("unloaded")), entry("b", Some("loaded"))];
    assert_eq!(default_model(&models).as_deref(), Some("b"));
    assert_eq!(default_model(&models[..1]).as_deref(), Some("a"));
}

#[test]
fn http_errors_are_readable() {
    let message = http_error_message(
        reqwest::StatusCode::UNAUTHORIZED,
        r#"{"error":{"code":401,"message":"Invalid API Key","type":"authentication_error"}}"#,
    );
    assert!(message.starts_with("server answered 401 Unauthorized: Invalid API Key"));
    assert!(message.contains("SLIMLLM_KEY"), "{message}");
    let message = http_error_message(reqwest::StatusCode::BAD_GATEWAY, "  plain text  ");
    assert_eq!(message, "server answered 502 Bad Gateway: plain text");
}
