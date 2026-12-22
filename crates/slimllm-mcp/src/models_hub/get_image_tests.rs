use slimllm_core::config::Config;
use slimllm_core::models::{Entry, FileSpec};
use slimllm_core::paths::AppPaths;

use super::tests::fake::{ok, serve};
use super::tests::{body, client, hash, rig};
use super::*;

/// A bundle-shaped entry: files under `fake/`, one URL each.
fn bundle(rig: &super::tests::Rig, base: &str, parts: &[(&str, &[u8])]) -> Entry {
    let files = parts
        .iter()
        .map(|(name, data)| FileSpec {
            path: format!("fake/{name}"),
            bytes: data.len() as u64,
            sha256: hash(rig, data),
            url: format!("{base}/{name}"),
        })
        .collect();
    Entry {
        id: "fake".into(),
        kind: Kind::Image,
        name: "Fake".into(),
        about: String::new(),
        files,
        licence: "MIT".into(),
        gated: false,
        min_vram_mib: None,
        suggested: false,
        place: None,
        engine_id: None,
        page: None,
        local_bytes: None,
        availability: Availability::Download { bytes_left: 0 },
    }
}

fn images(rig: &super::tests::Rig) -> std::path::PathBuf {
    slimllm_core::images_config::default_models_dir(
        &rig.root.join("models"),
        &rig.root.join("data"),
    )
}

fn put(rig: &super::tests::Rig, name: &str, data: &[u8]) {
    let dest = images(rig).join("fake").join(name);
    std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
    std::fs::write(dest, data).unwrap();
}

#[tokio::test]
async fn parts_already_on_the_pc_are_not_downloaded() {
    let rig = rig();
    let (a, b) = (body(3000, 1), body(2000, 2));
    let (base, seen) = serve(vec![("/a.bin".into(), ok(&a)), ("/b.bin".into(), ok(&b))]).await;
    let entry = bundle(&rig, &base, &[("a.bin", &a), ("b.bin", &b)]);
    put(&rig, "a.bin", &a);
    put(&rig, "b.bin", &b);
    rig.hub
        .get_image(&entry, &client(), &Cancel::new(), &|_| {})
        .await
        .unwrap();
    assert!(seen.lock().unwrap().is_empty(), "no request was made");
}

#[tokio::test]
async fn a_missing_part_is_the_only_one_fetched() {
    let rig = rig();
    let (a, b) = (body(3000, 1), body(2000, 2));
    let (base, seen) = serve(vec![("/a.bin".into(), ok(&a)), ("/b.bin".into(), ok(&b))]).await;
    let entry = bundle(&rig, &base, &[("a.bin", &a), ("b.bin", &b)]);
    put(&rig, "a.bin", &a);
    rig.hub
        .get_image(&entry, &client(), &Cancel::new(), &|_| {})
        .await
        .unwrap();
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert!(seen[0].starts_with("/b.bin"), "{seen:?}");
    assert_eq!(std::fs::read(images(&rig).join("fake/b.bin")).unwrap(), b);
    let saved = std::fs::read_to_string(rig.root.join("cfg").join("config.toml")).unwrap();
    let config = Config::from_toml(&saved).unwrap();
    assert_eq!(config.images.models_dir, Some(images(&rig)));
}

/// Needs the real bundle on C:\Models; run by hand.
#[tokio::test]
#[ignore = "needs the real image bundle in C:\\Models"]
async fn real_image_bundle_reuses_found_files() {
    let data = std::path::PathBuf::from(r"C:\SlimLLM-test\img\D.1");
    let paths = AppPaths::from_roots(
        data.join("cfg"),
        data,
        Some(std::path::PathBuf::from(r"C:\Models")),
    );
    let hub = Hub::new(Config::default(), paths, None);
    let id = hub.list_with(Some(Kind::Image), &[], None).remove(0).id;
    let done = std::sync::atomic::AtomicU64::new(0);
    let count = |p: Progress| done.store(p.bytes_done, std::sync::atomic::Ordering::SeqCst);
    hub.get(&id, &count).await.unwrap();
    assert_eq!(done.load(std::sync::atomic::Ordering::SeqCst), 0);
}
