//! `slimllm setup --images` and `setup --status` with the picture engine and NVIDIA's libraries
//! faked in a temporary data folder: nothing is downloaded.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use slimllm_core::setup;

fn run(dir: &Path, args: &[&str]) -> Output {
    // An existing file as the chat engine, so setup does not download one.
    let text = format!(
        "config_version = 1\n[paths]\ndata_dir = '{}'\n[engine]\ncommand = '{}'\n\
         models_dir = '{}'\n",
        dir.join("data").display(),
        env!("CARGO_BIN_EXE_slimllm"),
        dir.join("models").display(),
    );
    let config = dir.join("slimllm.toml");
    fs::write(&config, text).unwrap();
    Command::new(env!("CARGO_BIN_EXE_slimllm"))
        .arg("--config")
        .arg(&config)
        .arg("setup")
        .args(args)
        .env("RUST_LOG", "off")
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn status_json(dir: &Path) -> serde_json::Value {
    serde_json::from_str(&stdout(&run(dir, &["--status", "--json"]))).unwrap()
}

fn fake_files<'a>(folder: &Path, files: impl IntoIterator<Item = &'a str>) {
    fs::create_dir_all(folder).unwrap();
    for file in files.into_iter().chain([setup::STAMP]) {
        fs::write(folder.join(file), "x").unwrap();
    }
}

#[test]
fn status_names_the_picture_engine_and_images_skips_an_installed_one() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let parts = setup::parts();
    let engine = dir.join("data/engine").join(&parts.image_engine.dir);

    let missing = status_json(dir);
    assert_eq!(missing["image_engine"]["installed"], false);
    let folder = missing["image_engine"]["folder"].as_str().unwrap();
    assert!(folder.ends_with(&parts.image_engine.dir), "{folder}");
    assert!(stdout(&run(dir, &["--status"])).contains("Picture engine: missing"));

    let program = format!("sd-server{}", std::env::consts::EXE_SUFFIX);
    fake_files(&engine, [program.as_str()]);
    fake_files(
        &setup::cuda_dir(&dir.join("data"), parts),
        parts.cuda.files.iter().map(String::as_str),
    );

    let there = status_json(dir);
    assert_eq!(there["image_engine"]["installed"], true);
    assert_eq!(there["image_engine"]["download_bytes"], 0);
    assert!(stdout(&run(dir, &["--status"])).contains("Picture engine: installed in "));

    let text = stdout(&run(dir, &["--images", "--model", "none"]));
    assert!(text.contains("Picture engine: already there."), "{text}");
    assert!(
        text.contains("Images graphics card libraries: already there"),
        "{text}"
    );
}
