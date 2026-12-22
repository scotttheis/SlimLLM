use std::sync::{Arc, Mutex};
use std::time::Duration;

use slimllm_core::config::Config;
use slimllm_core::paths::AppPaths;

use super::super::jobs::Jobs;
use super::*;

#[path = "get_fake.rs"]
pub(super) mod fake;
use fake::{Reply, ok, serve};

pub(super) fn hash(rig: &Rig, body: &[u8]) -> String {
    let file = rig.root.join("hash.tmp");
    std::fs::write(&file, body).unwrap();
    download::hash_file(&file).unwrap()
}

pub(super) fn client() -> reqwest::Client {
    reqwest::Client::new()
}

pub(super) fn body(len: usize, seed: u8) -> Vec<u8> {
    (0..len).map(|i| (i as u8).wrapping_add(seed)).collect()
}

#[tokio::test]
async fn a_chat_starter_downloads_and_the_engine_needs_a_refresh() {
    let rig = rig();
    let data = body(5000, 1);
    let (base, _) = serve(vec![("/a.gguf".into(), ok(&data))]).await;
    let starters = vec![starter_with(
        "small",
        "A",
        &format!("{base}/a.gguf"),
        &data,
        hash(&rig, &data),
    )];
    let seen = Mutex::new(Vec::new());
    let record = |p: Progress| seen.lock().unwrap().push(p.bytes_done);
    let refresh = rig
        .hub
        .get_with("small", &starters, &client(), &record)
        .await
        .unwrap();
    assert!(refresh);
    assert_eq!(std::fs::read(rig.root.join("models/A.gguf")).unwrap(), data);
    assert_eq!(seen.lock().unwrap().last(), Some(&5000));
    assert_eq!(rig.hub.status("small"), None);
    let entry = rig
        .hub
        .list_with(Some(Kind::Chat), &starters, None)
        .into_iter()
        .find(|e| e.id == "small")
        .unwrap();
    assert_eq!(entry.availability, Availability::Ready);
    // Getting it again does nothing.
    assert!(
        !rig.hub
            .get_with("small", &starters, &client(), &|_| {})
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn a_part_file_is_resumed_with_a_range_request() {
    let rig = rig();
    let data = body(6000, 7);
    let (base, seen) = serve(vec![("/a.gguf".into(), ok(&data))]).await;
    let starters = vec![starter_with(
        "small",
        "A",
        &format!("{base}/a.gguf"),
        &data,
        hash(&rig, &data),
    )];
    std::fs::write(rig.root.join("models/A.gguf.part"), &data[..2500]).unwrap();
    rig.hub
        .get_with("small", &starters, &client(), &|_| {})
        .await
        .unwrap();
    assert_eq!(std::fs::read(rig.root.join("models/A.gguf")).unwrap(), data);
    assert_eq!(
        seen.lock().unwrap().as_slice(),
        ["/a.gguf range=Some(2500)"]
    );
}

#[tokio::test]
async fn a_bad_hash_is_refused_in_plain_words() {
    let rig = rig();
    let data = body(3000, 3);
    let (base, _) = serve(vec![("/a.gguf".into(), ok(&data))]).await;
    let mut starters = vec![starter_with(
        "small",
        "A",
        &format!("{base}/a.gguf"),
        &data,
        hash(&rig, &data),
    )];
    starters[0].sha256 = "1".repeat(64);
    let error = rig
        .hub
        .get_with("small", &starters, &client(), &|_| {})
        .await
        .unwrap_err();
    assert!(matches!(error, GetError::Failed(_)), "{error}");
    assert!(!rig.root.join("models/A.gguf").exists());
}

#[tokio::test]
async fn a_401_needs_a_sign_in() {
    let rig = rig();
    let data = body(100, 0);
    let (base, _) = serve(vec![(
        "/a.gguf".into(),
        Reply {
            status: 401,
            ..ok(&data)
        },
    )])
    .await;
    let starters = vec![starter_with(
        "small",
        "A",
        &format!("{base}/a.gguf"),
        &data,
        hash(&rig, &data),
    )];
    let error = rig
        .hub
        .get_with("small", &starters, &client(), &|_| {})
        .await
        .unwrap_err();
    assert!(matches!(error, GetError::NeedsSignIn(_)), "{error}");
    assert_eq!(rig.hub.status("small"), None);
}

#[tokio::test]
async fn a_403_with_a_token_needs_the_terms_page() {
    let rig = rig();
    let data = body(100, 0);
    let (base, _) = serve(vec![(
        "/g.bin".into(),
        Reply {
            status: 403,
            ..ok(&data)
        },
    )])
    .await;
    let mut entry = starter_entry(&rig, &format!("{base}/g.bin"), &data);
    entry.gated = true;
    entry.page = Some("https://huggingface.co/some/model".into());
    let error = fetch_files(
        &entry,
        &rig.root.join("models"),
        Some("tok"),
        &client(),
        &Cancel::new(),
        &|_| {},
    )
    .await
    .unwrap_err();
    assert_eq!(
        error,
        GetError::NeedsTerms {
            name: "G".into(),
            page: "https://huggingface.co/some/model".into()
        }
    );
    // Without a token the same answer is a sign-in request.
    let error = fetch_files(
        &entry,
        &rig.root.join("models"),
        None,
        &client(),
        &Cancel::new(),
        &|_| {},
    )
    .await
    .unwrap_err();
    assert!(matches!(error, GetError::NeedsSignIn(_)), "{error}");
}

fn starter_entry(rig: &Rig, url: &str, data: &[u8]) -> Entry {
    let spec = starter_with("g", "G", url, data, hash(rig, data));
    let mut entry = rig.hub.list_with(Some(Kind::Chat), &[spec], None).remove(0);
    entry.name = "G".into();
    entry.files[0].path = "g.bin".into();
    entry
}

#[tokio::test]
async fn not_enough_space_starts_nothing() {
    let mut rig = rig();
    rig.hub.jobs = Jobs::with_free_space(Box::new(|_| Some(500_000_000)));
    let data = body(2000, 5);
    let (base, seen) = serve(vec![("/a.gguf".into(), ok(&data))]).await;
    let starters = vec![starter_with(
        "small",
        "A",
        &format!("{base}/a.gguf"),
        &data,
        hash(&rig, &data),
    )];
    let error = rig
        .hub
        .get_with("small", &starters, &client(), &|_| {})
        .await
        .unwrap_err();
    let text = error.to_string();
    assert!(
        text.starts_with("Needs ") && text.contains("free on"),
        "{text}"
    );
    assert!(seen.lock().unwrap().is_empty(), "no request was made");
    assert!(!rig.root.join("models/A.gguf.part").exists());
}

#[tokio::test]
async fn cancel_stops_the_job_and_keeps_the_part_file() {
    let rig = Arc::new(rig());
    let data = body(4000, 9);
    let slow = Reply {
        delay: Duration::from_millis(1500),
        ..ok(&data)
    };
    let (base, _) = serve(vec![("/a.gguf".into(), slow)]).await;
    let starters = vec![starter_with(
        "small",
        "A",
        &format!("{base}/a.gguf"),
        &data,
        hash(&rig, &data),
    )];
    let job = {
        let rig = Arc::clone(&rig);
        tokio::spawn(async move {
            rig.hub
                .get_with("small", &starters, &client(), &|_| {})
                .await
        })
    };
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(rig.hub.cancel("small"));
    let result = job.await.unwrap();
    assert_eq!(result, Err(GetError::Cancelled));
    assert_eq!(rig.hub.status("small"), None);
    assert!(!rig.hub.cancel("small"), "nothing left to cancel");
}

#[tokio::test]
async fn a_second_request_waits_and_shows_as_downloading() {
    let rig = Arc::new(rig());
    let a = body(2000, 1);
    let b = body(2100, 2);
    let slow = Reply {
        delay: Duration::from_millis(800),
        ..ok(&a)
    };
    let (base, _) = serve(vec![("/a.gguf".into(), slow), ("/b.gguf".into(), ok(&b))]).await;
    let starters = vec![
        starter_with("small", "A", &format!("{base}/a.gguf"), &a, hash(&rig, &a)),
        starter_with("medium", "B", &format!("{base}/b.gguf"), &b, hash(&rig, &b)),
    ];
    let first = {
        let (rig, starters) = (Arc::clone(&rig), starters.clone());
        tokio::spawn(async move {
            rig.hub
                .get_with("small", &starters, &client(), &|_| {})
                .await
        })
    };
    tokio::time::sleep(Duration::from_millis(200)).await;
    let second = {
        let (rig, starters) = (Arc::clone(&rig), starters.clone());
        tokio::spawn(async move {
            rig.hub
                .get_with("medium", &starters, &client(), &|_| {})
                .await
        })
    };
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(
        rig.hub.status("medium"),
        Some(Availability::Downloading { done: 0, total: 0 })
    );
    assert!(
        !rig.root.join("models/B.gguf").exists(),
        "it has not started"
    );
    assert!(first.await.unwrap().unwrap());
    assert!(second.await.unwrap().unwrap());
    assert!(rig.root.join("models/B.gguf").exists());
}

#[tokio::test]
async fn a_waiting_job_can_be_stopped_before_its_turn() {
    let rig = Arc::new(rig());
    let turn = rig.hub.jobs.queue.lock().await;
    let job = {
        let rig = Arc::clone(&rig);
        tokio::spawn(async move { rig.hub.get_with("small", &[], &client(), &|_| {}).await })
    };
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(rig.hub.cancel("small"));
    assert_eq!(job.await.unwrap(), Err(GetError::Cancelled));
    assert_eq!(rig.hub.status("small"), None);
    drop(turn);
}

#[cfg(feature = "voice")]
#[test]
fn a_built_in_file_never_replaces_a_different_one() {
    let rig = rig();
    let entry = rig
        .hub
        .list_with(Some(Kind::Voice), &[], None)
        .into_iter()
        .find(|e| e.files.iter().any(|f| f.url.is_empty()))
        .unwrap();
    let file = entry.files.iter().find(|f| f.url.is_empty()).unwrap();
    let dest = rig.root.join(&file.path);
    std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
    std::fs::write(&dest, "mine").unwrap();
    assert!(write_bundled(&entry, &rig.root).is_err());
    assert_eq!(std::fs::read(&dest).unwrap(), b"mine");

    std::fs::remove_file(&dest).unwrap();
    write_bundled(&entry, &rig.root).unwrap();
    let good = std::fs::read_to_string(&dest).unwrap();
    // The same text with Windows line ends is put right.
    std::fs::write(&dest, good.replace('\n', "\r\n")).unwrap();
    write_bundled(&entry, &rig.root).unwrap();
    assert_eq!(std::fs::read_to_string(&dest).unwrap(), good);
}

#[tokio::test]
async fn an_unknown_model_is_a_plain_error() {
    let rig = rig();
    let error = rig
        .hub
        .get_with("nope", &[], &client(), &|_| {})
        .await
        .unwrap_err();
    assert!(error.to_string().contains("nope"));
}

pub(super) struct Rig {
    _tmp: tempfile::TempDir,
    pub(super) root: PathBuf,
    pub(super) hub: Hub,
}

pub(super) fn rig() -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    let paths = AppPaths::from_roots(
        root.join("cfg"),
        root.join("data"),
        Some(root.join("models")),
    );
    std::fs::create_dir_all(root.join("models")).unwrap();
    let hub = Hub::new(
        Config::default(),
        paths,
        Some(root.join("cfg").join("config.toml")),
    );
    Rig {
        _tmp: tmp,
        root,
        hub,
    }
}

fn starter_with(id: &str, name: &str, url: &str, data: &[u8], sha256: String) -> StarterModel {
    StarterModel {
        id: id.into(),
        name: name.into(),
        about: String::new(),
        file: format!("{name}.gguf"),
        bytes: data.len() as u64,
        sha256,
        url: url.into(),
        licence: "MIT".into(),
        min_vram_mib: 6000,
        mmproj: None,
    }
}
