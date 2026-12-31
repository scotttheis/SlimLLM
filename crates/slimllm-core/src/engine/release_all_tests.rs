//! "Release all models" with the fakes of the hand-over tests.

use super::*;
use crate::engine::release_all::release_all;

#[tokio::test]
async fn every_chat_model_is_unloaded_when_nothing_holds_the_card() {
    let dir = tempfile::tempdir().unwrap();
    let host = FakeHost::new(&["big", "small"], true);
    let done = release_all(&host, &paths(dir.path()), false).await.unwrap();
    assert_eq!(done.chat_models, ["big", "small"]);
    assert!(done.lease.is_none());
    assert_eq!(host.calls(), ["unload big", "unload small"]);
}

#[tokio::test]
async fn another_programs_hold_is_broken_only_with_force() {
    let dir = tempfile::tempdir().unwrap();
    let p = paths(dir.path());
    let mut owner = sleeper();
    let mut engine = sleeper();
    let mut foreign = lease::Lease::new(Owner::Images, "painter");
    foreign.pid = owner.id();
    foreign.pid_name = process::process_name(owner.id());
    foreign.child_pid = Some(engine.id());
    foreign.child_name = process::process_name(engine.id());
    foreign.restart_engine = true;
    lease::write_lease(&p, &foreign).unwrap();
    let host = FakeHost::new(&[], false);

    let refused = release_all(&host, &p, false).await.unwrap_err();
    assert!(refused.to_string().contains("force=true"));
    assert!(lease::lease_file(&p).exists());
    assert!(host.calls().is_empty());

    let done = release_all(&host, &p, true).await.unwrap();
    assert_eq!(done.lease.as_ref().unwrap().model, "painter");
    assert!(done.engine_restarted);
    assert!(!lease::lease_file(&p).exists());
    assert!(
        engine.try_wait().unwrap().is_some(),
        "the image engine ended"
    );
    assert!(
        owner.try_wait().unwrap().is_none(),
        "the program itself lives"
    );
    let _ = owner.kill();
    let _ = owner.wait();
}

/// The engine's record is gone, but the engine still runs and holds a model.
#[tokio::test]
async fn an_engine_without_its_record_is_asked_itself() {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let dir = tempfile::tempdir().unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut config = crate::config::Config::default();
    config.engine.port = listener.local_addr().unwrap().port();
    let engine = tokio::spawn(async move {
        let mut asked = Vec::new();
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut bytes = [0; 4096];
            let read = stream.read(&mut bytes).await.unwrap();
            let request = String::from_utf8_lossy(&bytes[..read]).into_owned();
            let body = r#"{"success":true,"data":[
                {"id":"big","status":{"value":"loaded"}},
                {"id":"small","status":{"value":"unloaded"}}]}"#;
            let head = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\nconnection: close";
            let answer = format!("{head}\r\ncontent-length: {}\r\n\r\n{body}", body.len());
            stream.write_all(answer.as_bytes()).await.unwrap();
            asked.push(request.lines().next().unwrap().to_owned());
        }
        asked
    });
    let host = SlimHost {
        config,
        config_path: None,
        paths: paths(dir.path()),
        exe: "slimllm".into(),
    };
    let done = release_all(&host, &host.paths, false).await.unwrap();
    assert_eq!(done.chat_models, ["big"]);
    let asked = engine.await.unwrap();
    assert!(asked[0].starts_with("GET /models"), "{asked:?}");
    assert!(asked[1].starts_with("POST /models/unload"), "{asked:?}");
}
