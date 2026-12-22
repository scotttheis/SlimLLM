//! Download tests against a local test server; nothing leaves this computer.

use std::sync::{Arc, Mutex};

use axum::Router;
use axum::extract::{Path as UrlPath, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use sha2::{Digest, Sha256};

use super::*;

/// (file, Range header, had a token) for one request.
type Seen = (String, Option<String>, bool);

#[derive(Clone, Default)]
struct Server {
    /// (file, Range header, had a token) for every request.
    seen: Arc<Mutex<Vec<Seen>>>,
}

fn content(name: &str) -> Vec<u8> {
    (0..10_000u32)
        .map(|i| (i.wrapping_mul(31) ^ name.len() as u32) as u8)
        .collect()
}

async fn serve_file(
    State(server): State<Server>,
    UrlPath(name): UrlPath<String>,
    headers: HeaderMap,
) -> Response {
    let range = headers
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    server
        .seen
        .lock()
        .unwrap()
        .push((name.clone(), range.clone(), token.is_some()));
    if name.starts_with("gated") && token.as_deref() != Some("Bearer hf_testtoken") {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let body = content(&name);
    match range.and_then(|r| r.strip_prefix("bytes=").map(str::to_owned)) {
        Some(from) => {
            let start: usize = from.trim_end_matches('-').parse().unwrap();
            (StatusCode::PARTIAL_CONTENT, body[start..].to_vec()).into_response()
        }
        None => (StatusCode::OK, body).into_response(),
    }
}

async fn start() -> (String, Server) {
    let server = Server::default();
    let app = Router::new()
        .route("/files/{name}", axum::routing::get(serve_file))
        .with_state(server.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{address}/files"), server)
}

fn file(base: &str, dir: &Path, name: &str) -> DownloadFile {
    let bytes = content(name);
    DownloadFile {
        path: name.into(),
        url: format!("{base}/{name}"),
        dest: dir.join(name),
        bytes: bytes.len() as u64,
        sha256: hex::encode(Sha256::digest(&bytes)),
    }
}

async fn run(
    files: &[DownloadFile],
    token: Option<&str>,
    cancel: &Cancel,
) -> Result<Vec<Progress>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    let progress = move |p: Progress| log.lock().unwrap().push(p);
    download(files, &reqwest::Client::new(), token, cancel, &progress).await?;
    let collected = seen.lock().unwrap().clone();
    Ok(collected)
}

#[tokio::test]
async fn every_file_is_fetched_checked_and_renamed() {
    let (base, _server) = start().await;
    let tmp = tempfile::tempdir().unwrap();
    let files = [
        file(&base, tmp.path(), "a.json"),
        file(&base, tmp.path(), "b.safetensors"),
    ];
    let progress = run(&files, None, &Cancel::new()).await.unwrap();
    for f in &files {
        assert_eq!(std::fs::read(&f.dest).unwrap(), content(&f.path));
        assert!(!part_path(&f.dest).exists());
    }
    let last = progress.last().unwrap();
    assert_eq!((last.files_done, last.files_total), (2, 2));
    assert_eq!(last.bytes_done, last.bytes_total);
}

#[tokio::test]
async fn an_interrupted_file_resumes_with_a_range_request() {
    let (base, server) = start().await;
    let tmp = tempfile::tempdir().unwrap();
    let f = file(&base, tmp.path(), "model.safetensors");
    std::fs::write(part_path(&f.dest), &content(&f.path)[..4_000]).unwrap();
    run(std::slice::from_ref(&f), None, &Cancel::new())
        .await
        .unwrap();
    assert_eq!(std::fs::read(&f.dest).unwrap(), content(&f.path));
    let seen = server.seen.lock().unwrap().clone();
    assert_eq!(seen[0].1.as_deref(), Some("bytes=4000-"));
}

#[tokio::test]
async fn a_wrong_hash_is_refused_and_leaves_nothing_behind() {
    let (base, _server) = start().await;
    let tmp = tempfile::tempdir().unwrap();
    let mut f = file(&base, tmp.path(), "x.json");
    f.sha256 = "0".repeat(64);
    let error = run(std::slice::from_ref(&f), None, &Cancel::new())
        .await
        .unwrap_err();
    assert!(error.to_string().contains("did not match"), "{error}");
    assert!(!f.dest.exists());
    assert!(!part_path(&f.dest).exists());
}

#[tokio::test]
async fn a_gated_file_needs_the_token_and_only_then_downloads() {
    let (base, server) = start().await;
    let tmp = tempfile::tempdir().unwrap();
    let f = file(&base, tmp.path(), "gated.safetensors");
    let error = run(std::slice::from_ref(&f), None, &Cancel::new())
        .await
        .unwrap_err();
    assert!(matches!(error, AudioError::NeedsSignIn(_)), "{error}");
    run(
        std::slice::from_ref(&f),
        Some("hf_testtoken"),
        &Cancel::new(),
    )
    .await
    .unwrap();
    assert!(f.dest.is_file());
    let seen = server.seen.lock().unwrap().clone();
    assert_eq!(seen.iter().map(|s| s.2).collect::<Vec<_>>(), [false, true]);
}

#[tokio::test]
async fn present_files_are_skipped_or_refused_never_overwritten() {
    let (base, server) = start().await;
    let tmp = tempfile::tempdir().unwrap();
    let good = file(&base, tmp.path(), "good.json");
    std::fs::write(&good.dest, content("good.json")).unwrap();
    run(std::slice::from_ref(&good), None, &Cancel::new())
        .await
        .unwrap();
    assert!(
        server.seen.lock().unwrap().is_empty(),
        "no request for a good file"
    );
    let other = file(&base, tmp.path(), "mine.json");
    std::fs::write(&other.dest, b"the user's own file").unwrap();
    let error = run(std::slice::from_ref(&other), None, &Cancel::new())
        .await
        .unwrap_err();
    assert!(error.to_string().contains("move it away"), "{error}");
    assert_eq!(std::fs::read(&other.dest).unwrap(), b"the user's own file");
}

#[tokio::test]
async fn cancel_keeps_the_part_file_for_a_resume() {
    let (base, _server) = start().await;
    let tmp = tempfile::tempdir().unwrap();
    let f = file(&base, tmp.path(), "big.safetensors");
    std::fs::create_dir_all(f.dest.parent().unwrap()).unwrap();
    std::fs::write(part_path(&f.dest), b"so far").unwrap();
    let cancel = Cancel::new();
    cancel.cancel();
    let error = run(std::slice::from_ref(&f), None, &cancel)
        .await
        .unwrap_err();
    assert!(matches!(error, AudioError::Cancelled), "{error}");
    assert!(!f.dest.exists());
    assert_eq!(std::fs::read(part_path(&f.dest)).unwrap(), b"so far");
}

#[test]
fn urls_come_from_the_pinned_revision_and_unsafe_paths_are_refused() {
    let manifest = crate::manifest::Manifest::built_in().unwrap();
    let kokoro = manifest.model("kokoro-82m").unwrap();
    let files = plan(kokoro, Path::new("/models")).unwrap();
    assert_eq!(
        files[0].url,
        format!(
            "https://huggingface.co/hexgrad/Kokoro-82M/resolve/{}/config.json",
            kokoro.source_revision
        )
    );
    assert_eq!(
        files[0].dest,
        Path::new("/models").join("Kokoro-82M").join("config.json")
    );
    let mut bad = kokoro.clone();
    bad.files[0].path = "../escape.json".into();
    assert!(plan(&bad, Path::new("/models")).is_err());
}

/// A server that sends the headers and the first 100 bytes, then keeps the connection open and
/// silent, like a network that dropped without closing.
async fn start_stalling() -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut request = [0u8; 4096];
                let _ = socket.read(&mut request).await;
                let body = content("stall.safetensors");
                let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
                socket.write_all(head.as_bytes()).await.unwrap();
                socket.write_all(&body[..100]).await.unwrap();
                tokio::time::sleep(std::time::Duration::from_secs(600)).await;
            });
        }
    });
    format!("http://{address}/files")
}

#[tokio::test]
async fn cancel_stops_a_download_whose_connection_went_quiet() {
    let base = start_stalling().await;
    let tmp = tempfile::tempdir().unwrap();
    let f = file(&base, tmp.path(), "stall.safetensors");
    let cancel = Cancel::new();
    let canceller = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
        canceller.cancel();
    });
    let started = std::time::Instant::now();
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        run(std::slice::from_ref(&f), None, &cancel),
    )
    .await
    .expect("cancel must end a download that receives nothing");
    assert!(matches!(result, Err(AudioError::Cancelled)), "{result:?}");
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
    assert_eq!(std::fs::metadata(part_path(&f.dest)).unwrap().len(), 100);
}

#[tokio::test]
async fn a_download_that_receives_nothing_stops_with_a_clear_error() {
    let base = start_stalling().await;
    let tmp = tempfile::tempdir().unwrap();
    let f = file(&base, tmp.path(), "stall.safetensors");
    let result = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        run(std::slice::from_ref(&f), None, &Cancel::new()),
    )
    .await
    .expect("a silent connection must not hang the download");
    let error = result.unwrap_err().to_string();
    assert!(error.contains("received nothing"), "{error}");
    assert!(part_path(&f.dest).exists());
    assert!(!f.dest.exists());
}
