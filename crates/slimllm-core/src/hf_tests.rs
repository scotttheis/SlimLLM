use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::*;
use crate::download::{Cancel, DownloadError, DownloadFile};

/// A one-route fake server: answers every request with `status` and `body`, and records each
/// request's text.
async fn serve(status: u16, body: &'static str) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let log = Arc::clone(&log);
            tokio::spawn(async move {
                let mut buf = vec![0u8; 8192];
                let n = socket.read(&mut buf).await.unwrap_or(0);
                log.lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&buf[..n]).to_lowercase());
                let reply = format!(
                    "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = socket.write_all(reply.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    (base, seen)
}

#[test]
fn save_load_and_forget_round_trip() {
    let tmp = tempfile::tempdir().unwrap();
    assert_eq!(load(tmp.path()), None);
    save(tmp.path(), "  hf_abcdefgh123  ").unwrap();
    assert_eq!(load(tmp.path()).as_deref(), Some("hf_abcdefgh123"));
    assert_eq!(path(tmp.path()), tmp.path().join("hf_token.txt"));
    assert!(forget(tmp.path()).unwrap());
    assert!(!forget(tmp.path()).unwrap());
    assert_eq!(load(tmp.path()), None);
}

#[test]
fn whitespace_inside_and_short_tokens_are_refused() {
    let tmp = tempfile::tempdir().unwrap();
    assert!(save(tmp.path(), "short").is_err());
    assert!(save(tmp.path(), "hf_has a space").is_err());
    assert!(!path(tmp.path()).exists());
}

#[tokio::test]
async fn whoami_returns_the_name_and_sends_the_token() {
    let (base, seen) = serve(200, r#"{"name":"alice"}"#).await;
    let name = whoami_at(
        &reqwest::Client::new(),
        &format!("{base}/api/whoami-v2"),
        "hf_tok12345",
    )
    .await
    .unwrap();
    assert_eq!(name, "alice");
    let request = seen.lock().unwrap()[0].clone();
    assert!(
        request.contains("authorization: bearer hf_tok12345"),
        "{request}"
    );
}

#[tokio::test]
async fn whoami_401_is_refused() {
    let (base, _) = serve(401, r#"{"error":"Invalid credentials"}"#).await;
    let error = whoami_at(&reqwest::Client::new(), &base, "hf_tok12345")
        .await
        .unwrap_err();
    assert!(matches!(error, HfError::Refused), "{error}");
}

#[tokio::test]
async fn whoami_without_a_server_is_a_network_error() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    let error = whoami_at(&reqwest::Client::new(), &base, "hf_tok12345")
        .await
        .unwrap_err();
    assert!(matches!(error, HfError::Network(_)), "{error}");
}

#[tokio::test]
async fn connect_saves_only_an_accepted_token() {
    let tmp = tempfile::tempdir().unwrap();
    let client = reqwest::Client::new();

    let (bad, _) = serve(401, "{}").await;
    let error = connect_at(tmp.path(), &client, &bad, "hf_refused1")
        .await
        .unwrap_err();
    assert!(matches!(error, HfError::Refused));
    assert_eq!(load(tmp.path()), None);

    let (never, seen) = serve(200, r#"{"name":"bob"}"#).await;
    let error = connect_at(tmp.path(), &client, &never, "hf has space")
        .await
        .unwrap_err();
    assert!(matches!(error, HfError::Malformed));
    assert!(seen.lock().unwrap().is_empty(), "nothing is sent for junk");
    assert_eq!(load(tmp.path()), None);

    let (good, _) = serve(200, r#"{"name":"bob"}"#).await;
    let name = connect_at(tmp.path(), &client, &good, "  hf_accepted1  ")
        .await
        .unwrap();
    assert_eq!(name, "bob");
    assert_eq!(load(tmp.path()).as_deref(), Some("hf_accepted1"));
}

async fn fetch(status: u16, token: Option<&str>) -> DownloadError {
    let (base, _) = serve(status, "no").await;
    let tmp = tempfile::tempdir().unwrap();
    let file = DownloadFile {
        path: "m/model.safetensors".into(),
        url: format!("{base}/model.safetensors"),
        dest: tmp.path().join("model.safetensors"),
        bytes: 2,
        sha256: String::new(),
    };
    crate::download::download(
        &[file],
        &reqwest::Client::new(),
        token,
        &Cancel::new(),
        std::time::Duration::from_secs(5),
        &|_| {},
    )
    .await
    .unwrap_err()
}

#[tokio::test]
async fn a_403_with_a_token_needs_terms_and_every_other_refusal_needs_sign_in() {
    assert!(matches!(
        fetch(403, Some("hf_tok12345")).await,
        DownloadError::NeedsTerms(_)
    ));
    assert!(matches!(
        fetch(403, None).await,
        DownloadError::NeedsSignIn(_)
    ));
    assert!(matches!(
        fetch(401, None).await,
        DownloadError::NeedsSignIn(_)
    ));
    assert!(matches!(
        fetch(401, Some("hf_tok12345")).await,
        DownloadError::NeedsSignIn(_)
    ));
}
