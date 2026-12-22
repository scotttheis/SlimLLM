use std::io::{Cursor, Write};
use std::sync::Mutex;

use sha2::{Digest, Sha256};
use zip::write::SimpleFileOptions;

use super::*;

fn archive(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, text) in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(text.as_bytes()).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn temp_paths(root: &Path) -> AppPaths {
    AppPaths::from_roots(
        root.join("config"),
        root.join("data"),
        Some(root.join("models")),
    )
}

fn engine_zip() -> Vec<u8> {
    archive(&[
        ("llama-server.exe", "server"),
        ("llama-server", "server"),
        ("llama-server-impl.dll", "impl"),
        ("ggml-cuda.dll", "cuda"),
        ("llama.dll", "llama"),
        ("llama-cli.exe", "cli"),
        ("llama-cli-impl.dll", "cli impl"),
        ("LICENSE-curl", "licence"),
        ("sub/../../escape.dll", "outside"),
    ])
}

#[test]
fn the_built_in_parts_list_is_complete_and_pinned() {
    let parts = parts();
    assert_eq!(parts.format_version, 1);
    assert_eq!(parts.engine.release, "b12069");
    let windows = parts.engine_assets("windows-x86_64");
    assert_eq!(windows.len(), 2, "engine and CUDA runtime");
    for asset in &parts.engine.assets {
        assert_eq!(asset.sha256.len(), 64, "{}", asset.file);
        assert!(
            asset
                .sha256
                .chars()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );
        assert!(asset.bytes > 1_000_000);
        assert!(asset.urls[0].contains(&format!("/download/{}/", parts.engine.release)));
    }
    assert!(!parts.models.is_empty());
    for model in &parts.models {
        assert_eq!(model.sha256.len(), 64, "{}", model.id);
        assert!(model.url.ends_with(".gguf"), "{}", model.id);
        if let Some(extra) = &model.mmproj {
            assert_eq!(extra.sha256.len(), 64, "{}", model.id);
            assert!(extra.file.contains("mmproj"), "{}", model.id);
            assert_eq!(extra.file.split('/').next(), model.file.split('/').next());
        }
        // Pinned to a commit, never a branch that can move.
        let revision = model
            .url
            .split("/resolve/")
            .nth(1)
            .unwrap()
            .split('/')
            .next()
            .unwrap();
        assert_eq!(revision.len(), 40, "{} is not pinned", model.id);
        assert!(model.file.ends_with(".gguf"));
    }
    assert!(parts.model("SMALL").is_some());
}

#[test]
fn the_recommended_model_fits_the_card() {
    let parts = parts();
    let pick = |mib| parts.recommended_model(mib).unwrap().id.clone();
    assert_eq!(pick(None), "qwen-4b-vision");
    assert_eq!(pick(Some(4096)), "qwen-4b-vision");
    assert_eq!(pick(Some(8192)), "qwen-9b-vision");
    assert_eq!(pick(Some(12288)), "qwen-9b-vision");
    assert_eq!(pick(Some(16384)), "qwen-9b-vision");
    assert_eq!(pick(Some(24576)), "qwen-27b-vision");
    // Every pick names a listed model that fits its own tier.
    for tier in &parts.picks {
        for id in tier.ids() {
            let model = parts.model(id).unwrap_or_else(|| panic!("no model {id}"));
            assert!(model.min_vram_mib <= tier.min_vram_mib, "{id}");
        }
    }
}

#[test]
fn a_mac_keeps_memory_for_the_system() {
    assert_eq!(super::mac_model_mib(8 * 1024), 4096);
    assert_eq!(super::mac_model_mib(16 * 1024), 11469);
    assert_eq!(super::mac_model_mib(64 * 1024), 45876);
}

#[test]
fn only_the_server_and_its_libraries_are_unpacked() {
    for keep in [
        "llama-server.exe",
        "llama-server-impl.dll",
        "llama.dll",
        "llama-common.dll",
        "ggml-cuda.dll",
        "cublas64_12.dll",
        "libomp.dll",
        "LICENSE-LLVM-OpenMP",
        "libggml-cuda.so",
    ] {
        assert!(wanted_file(keep), "{keep} should be kept");
    }
    for skip in [
        "llama-cli.exe",
        "llama-cli-impl.dll",
        "llama-bench.exe",
        "README.md",
    ] {
        assert!(!wanted_file(skip), "{skip} should be left out");
    }
}

#[test]
fn unpacking_installs_a_flat_engine_with_a_stamp() {
    let temp = tempfile::tempdir().unwrap();
    let zip_path = temp.path().join("engine.zip");
    std::fs::write(&zip_path, engine_zip()).unwrap();
    let dir = temp.path().join("engine").join("llama.cpp-test");
    // A leftover unfinished attempt is replaced.
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("old.dll"), "old").unwrap();

    let program = unpack(&[zip_path], &dir, "test", server_file_name(), wanted_file).unwrap();
    assert_eq!(program, dir.join(server_file_name()));
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let expected_server = if cfg!(windows) {
        "llama-server.exe"
    } else {
        "llama-server"
    };
    assert!(names.contains(&expected_server.to_owned()));
    assert!(
        !names.contains(&"escape.dll".to_owned()),
        "a name leaving the folder is skipped"
    );
    assert!(!names.contains(&"llama-cli.exe".to_owned()));
    assert!(!names.contains(&"llama-cli-impl.dll".to_owned()));
    assert!(!names.contains(&"old.dll".to_owned()));
    assert!(names.contains(&STAMP.to_owned()));
    assert!(!temp.path().join("escape.dll").exists());
    assert!(
        !temp
            .path()
            .join("engine")
            .join("llama.cpp-test.tmp")
            .exists()
    );
}

#[test]
fn an_archive_without_the_server_is_not_installed() {
    let temp = tempfile::tempdir().unwrap();
    let zip_path = temp.path().join("runtime.zip");
    std::fs::write(&zip_path, archive(&[("cudart64_12.dll", "rt")])).unwrap();
    let dir = temp.path().join("llama.cpp-test");
    let error = unpack(&[zip_path], &dir, "test", server_file_name(), wanted_file).unwrap_err();
    assert!(error.to_string().contains("llama-server"), "{error}");
    assert!(!dir.exists());
}

#[test]
fn the_installed_engine_is_used_only_for_a_bare_command() {
    let temp = tempfile::tempdir().unwrap();
    let paths = temp_paths(temp.path());
    let parts = parts();
    let bare = Path::new("llama-server");
    let written = temp.path().join("my").join("llama-server.exe");
    assert_eq!(engine_program(bare, &paths, parts), bare);
    assert_eq!(installed_engine(&paths, parts), None);

    let dir = engine_dir(&paths, parts);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(server_file_name()), "x").unwrap();
    assert_eq!(
        installed_engine(&paths, parts),
        None,
        "no stamp: unfinished"
    );
    std::fs::write(dir.join(STAMP), "{}").unwrap();
    let installed = dir.join(server_file_name());
    assert_eq!(
        installed_engine(&paths, parts).as_deref(),
        Some(installed.as_path())
    );
    assert_eq!(engine_program(bare, &paths, parts), installed);
    assert_eq!(engine_program(&written, &paths, parts), written);
}

#[test]
fn status_says_what_is_missing() {
    let temp = tempfile::tempdir().unwrap();
    let paths = temp_paths(temp.path());
    std::fs::create_dir_all(paths.models_dir()).unwrap();
    let mut config = Config::default();
    config.engine.command = temp.path().join("nowhere").join("llama-server.exe");
    let status = status(&config, &paths);
    assert_eq!(status.engine, EngineSource::Missing);
    assert_eq!(status.models_found, 0);
    assert!(status.needs_setup);

    let program = temp.path().join("llama-server.exe");
    std::fs::write(&program, "x").unwrap();
    std::fs::write(paths.models_dir().join("tiny.gguf"), "GGUF").unwrap();
    config.engine.command.clone_from(&program);
    let status = super::status(&config, &paths);
    assert_eq!(status.engine, EngineSource::Config);
    assert_eq!(status.engine_program, Some(program));
    assert_eq!(status.engine_download_bytes, 0);
    assert_eq!(status.models_found, 1);
    assert!(!status.needs_setup);
}

#[test]
fn steps_read_as_plain_words() {
    let step = Step {
        stage: Stage::Engine,
        progress: Progress {
            bytes_done: 120_000_000,
            bytes_total: 678_295_351,
            ..Progress::default()
        },
    };
    assert_eq!(
        step.words(),
        "Downloading the chat engine: 120 MB of 678 MB"
    );
    assert_eq!(size_words(3_032_091_584), "3.0 GB");
    assert_eq!(parse_first_number("24576\n"), Some(24576));
    assert_eq!(parse_first_number(""), None);
}

/// A one-file HTTP server: answers every GET with `body` (no range support, which the
/// downloader handles by starting over).
async fn serve(body: Vec<u8>) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let body = body.clone();
            tokio::spawn(async move {
                let mut buffer = [0u8; 4096];
                let _ = socket.read(&mut buffer).await;
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(&body).await;
            });
        }
    });
    format!("http://{address}")
}

#[tokio::test]
async fn install_downloads_checks_unpacks_and_falls_back_to_a_copy() {
    let body = engine_zip();
    let sha256 = hex::encode(Sha256::digest(&body));
    let base = serve(body.clone()).await;
    // A port nobody listens on: the first address fails, the copy works.
    let dead = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", listener.local_addr().unwrap())
    };
    let mut parts = parts().clone();
    parts.engine.dir = "llama.cpp-test".to_owned();
    parts.engine.assets = vec![EngineAsset {
        platform: "test-os".to_owned(),
        file: "engine.zip".to_owned(),
        bytes: body.len() as u64,
        sha256,
        urls: vec![format!("{dead}/engine.zip"), format!("{base}/engine.zip")],
    }];
    let temp = tempfile::tempdir().unwrap();
    let paths = temp_paths(temp.path());
    let client = reqwest::Client::new();
    let steps = Mutex::new(Vec::new());
    let record = |step: Step| steps.lock().unwrap().push(step.stage);
    let program = install_engine(&paths, &parts, "test-os", &client, &Cancel::new(), &record)
        .await
        .unwrap();
    assert_eq!(installed_engine(&paths, &parts), Some(program.clone()));
    assert!(
        !engine_root(&paths).join("downloads").exists(),
        "archives removed"
    );
    let seen = steps.lock().unwrap().clone();
    assert_eq!(seen.first(), Some(&Stage::Engine));
    assert_eq!(seen.last(), Some(&Stage::Unpacking));

    // A second run finds it and downloads nothing.
    let again = install_engine(&paths, &parts, "test-os", &client, &Cancel::new(), &|_| {})
        .await
        .unwrap();
    assert_eq!(again, program);

    // No download for this platform: a clear message.
    std::fs::remove_dir_all(engine_dir(&paths, &parts)).unwrap();
    let error = install_engine(&paths, &parts, "other-os", &client, &Cancel::new(), &|_| {})
        .await
        .unwrap_err();
    assert!(error.to_string().contains("other-os"), "{error}");
}

#[test]
fn missing_runtime_files_are_named_with_the_installer() {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("vcruntime140.dll"), b"x").unwrap();
    let missing = super::runtime::missing_in(root.path());
    assert_eq!(
        missing,
        ["msvcp140.dll", "vcruntime140_1.dll", "vcomp140.dll"]
    );
    let help = super::runtime_help(&missing).unwrap();
    assert!(help.contains("msvcp140.dll") && help.contains(super::RUNTIME_URL));
    assert_eq!(super::runtime_help(&[]), None);
}

#[test]
fn status_counts_a_model_found_in_another_program() {
    use crate::models::Kind;
    use crate::models::places::{PlaceEntry, Places};
    let temp = tempfile::tempdir().unwrap();
    let paths = temp_paths(temp.path());
    let mut config = Config::default();
    config.engine.command = temp.path().join("nowhere").join("llama-server.exe");
    assert_eq!(status(&config, &paths).models_found, 0);

    let lm = temp.path().join("lmstudio");
    std::fs::create_dir_all(&lm).unwrap();
    let file = lm.join("Found-Q4.gguf");
    std::fs::write(&file, "GGUF").unwrap();
    let mut places = Places::default();
    places.set(PlaceEntry {
        id: "found:Found-Q4".to_owned(),
        kind: Kind::Chat,
        path: file,
        found_in: Some("LM Studio".to_owned()),
    });
    places.save(paths.data_dir()).unwrap();
    assert_eq!(status(&config, &paths).models_found, 1);
}

#[test]
fn the_image_engine_is_pinned() {
    let parts = parts();
    assert_eq!(parts.image_engine.release, "master-1221-9e2415c");
    let windows = parts.image_engine_assets("windows-x86_64");
    assert_eq!(windows.len(), 1);
    assert_eq!(
        windows[0].sha256,
        "d1113ee454c9f4304b27096e98c2b276bf3b3b69c7dcc504bd45512fb36e30ad"
    );
    assert_eq!(windows[0].bytes, 441_745_528);
    assert!(parts.image_engine_assets("linux-x86_64").is_empty());
    for url in &windows[0].urls {
        assert!(url.starts_with(
            "https://github.com/leejet/stable-diffusion.cpp/releases/download/master-1221-9e2415c/"
        ));
    }
}
