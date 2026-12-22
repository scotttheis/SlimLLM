use std::fs;

use slimllm_audio::manifest::Manifest;
use slimllm_core::engine::lease::{Lease, lease_file, write_lease};
use slimllm_core::paths::AppPaths;
use tempfile::tempdir;

use crate::Ctx;
use crate::doctor::{Level, Report};

use super::{check_enabled, ffmpeg_line, lease_line, model_lines};

const HELLO: &[u8] = b"hello";
const HELLO_SHA256: &str = "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824";

fn manifest(bytes: u64, sha256: &str, optional: bool) -> Manifest {
    let optional_model = if optional {
        r#"
[[model]]
id = "future-model"
name = "Future model"
engine = "kokoro"
dir = "future-model"
default = false
source = "local"
licence = "MIT"
status = "download"
files_from = "huggingface"
files = []
"#
    } else {
        ""
    };
    let text = format!(
        r#"
format_version = 1
[[model]]
id = "tiny-default"
name = "Tiny default"
engine = "kokoro"
dir = "tiny-default"
default = true
source = "local"
licence = "MIT"
status = "installed"
files = [{{ path = "weights.safetensors", bytes = {bytes}, sha256 = "{sha256}" }}]
{optional_model}
"#
    );
    Manifest::parse(&text).unwrap()
}

fn install_default(models_dir: &std::path::Path, contents: &[u8]) {
    let folder = models_dir.join("tiny-default");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("weights.safetensors"), contents).unwrap();
}

fn context(temp: &std::path::Path, models_dir: &std::path::Path, ffmpeg: &str) -> Ctx {
    let data_dir = temp.join("data");
    let mut config = slimllm_core::config::Config::default();
    config.audio.enabled = true;
    config.audio.models_dir = Some(models_dir.to_path_buf());
    config.audio.ffmpeg = ffmpeg.to_owned();
    Ctx {
        config,
        config_path: None,
        paths: AppPaths::from_roots(temp.join("config"), data_dir, None),
    }
}

fn line_for<'a>(lines: &'a [super::AudioLine], name: &str) -> &'a super::AudioLine {
    lines.iter().find(|line| line.what.contains(name)).unwrap()
}

#[test]
fn correct_hash_passes() {
    let temp = tempdir().unwrap();
    install_default(temp.path(), HELLO);
    let manifest = manifest(HELLO.len() as u64, HELLO_SHA256, false);

    let lines = model_lines(&manifest, temp.path(), true);

    let line = line_for(&lines, "Tiny default");
    assert!(matches!(line.level, Level::Ok));
    assert!(line.detail.contains("SHA-256"));
}

#[test]
fn flipped_byte_fails_and_names_the_model_file() {
    let temp = tempdir().unwrap();
    let mut changed = HELLO.to_vec();
    changed[0] ^= 1;
    install_default(temp.path(), &changed);
    let manifest = manifest(HELLO.len() as u64, HELLO_SHA256, false);

    let lines = model_lines(&manifest, temp.path(), true);

    let line = line_for(&lines, "weights.safetensors");
    assert!(matches!(line.level, Level::Fail));
    assert!(line.what.contains("Tiny default"));
    assert!(line.detail.contains("SHA-256"));
}

/// 14.5: `doctor --quick` (what MCP `doctor` runs by default) reads no file contents, so it
/// finishes in seconds even while a model loads from the same disk; sizes are still checked.
#[test]
fn quick_check_compares_sizes_only() {
    let temp = tempdir().unwrap();
    let mut changed = HELLO.to_vec();
    changed[0] ^= 1;
    install_default(temp.path(), &changed);
    let manifest = manifest(HELLO.len() as u64, HELLO_SHA256, false);

    let lines = model_lines(&manifest, temp.path(), false);
    let line = line_for(&lines, "Tiny default");
    assert!(matches!(line.level, Level::Ok));
    assert!(line.detail.contains("SHA-256 not checked"));

    install_default(temp.path(), b"hello!");
    let lines = model_lines(&manifest, temp.path(), false);
    let line = line_for(&lines, "weights.safetensors");
    assert!(matches!(line.level, Level::Fail));
    assert!(line.detail.contains("size"));
}

#[test]
fn wrong_size_fails_and_names_the_model_file() {
    let temp = tempdir().unwrap();
    install_default(temp.path(), b"hello!");
    let manifest = manifest(HELLO.len() as u64, HELLO_SHA256, false);

    let lines = model_lines(&manifest, temp.path(), true);

    let line = line_for(&lines, "weights.safetensors");
    assert!(matches!(line.level, Level::Fail));
    assert!(line.what.contains("Tiny default"));
    assert!(line.detail.contains("size"));
}

#[test]
fn missing_default_model_fails() {
    let temp = tempdir().unwrap();
    let manifest = manifest(HELLO.len() as u64, HELLO_SHA256, false);

    let lines = model_lines(&manifest, temp.path(), true);

    let line = line_for(&lines, "Tiny default");
    assert!(matches!(line.level, Level::Fail));
    assert!(line.detail.contains("not installed"));
}

#[test]
fn absent_download_only_model_is_optional() {
    let temp = tempdir().unwrap();
    install_default(temp.path(), HELLO);
    let manifest = manifest(HELLO.len() as u64, HELLO_SHA256, true);

    let lines = model_lines(&manifest, temp.path(), true);

    let line = line_for(&lines, "Future model");
    assert!(matches!(line.level, Level::Ok));
    assert!(line.detail.contains("not installed (optional)"));
}

#[tokio::test]
async fn missing_ffmpeg_warns_without_failing_the_report() {
    let temp = tempdir().unwrap();
    let program = temp.path().join("no-ffmpeg-program").display().to_string();

    let line = ffmpeg_line(&program).await;

    assert!(matches!(line.level, Level::Warn));
    assert!(line.detail.contains("MP3/M4B export is unavailable"));
    assert_eq!(
        line.fix,
        "install ffmpeg or set [audio] ffmpeg to its full path"
    );
    let mut report = Report {
        failed: 0,
        warned: 0,
    };
    report.line(line.level, &line.what, &line.detail, &line.fix);
    assert_eq!(report.failed, 0);
    assert_eq!(report.warned, 1);
}

#[tokio::test]
async fn configured_missing_ffmpeg_warns_without_a_doctor_failure() {
    let temp = tempdir().unwrap();
    install_default(temp.path(), HELLO);
    let manifest = manifest(HELLO.len() as u64, HELLO_SHA256, false);
    let ffmpeg = temp.path().join("missing-ffmpeg").display().to_string();
    let ctx = context(temp.path(), temp.path(), &ffmpeg);
    let mut report = Report {
        failed: 0,
        warned: 0,
    };

    check_enabled(&ctx, &mut report, false, Ok(manifest), false).await;

    assert_eq!(report.failed, 0);
    assert_eq!(report.warned, 2);
}

fn paths(temp: &std::path::Path) -> AppPaths {
    AppPaths::from_roots(
        temp.join("config"),
        temp.join("data"),
        Some(temp.join("chat-models")),
    )
}

#[test]
fn live_lease_names_owner_and_says_chat_and_api_are_paused() {
    let temp = tempdir().unwrap();
    let paths = paths(temp.path());
    fs::create_dir_all(paths.data_dir()).unwrap();
    write_lease(&paths, &Lease::for_this_process("tiny-default")).unwrap();

    let line = lease_line(&paths);

    assert!(matches!(line.level, Level::Warn));
    assert!(line.detail.contains("tiny-default"));
    assert!(line.detail.contains(&std::process::id().to_string()));
    assert!(
        line.detail
            .contains("API clients pause while Audio holds the GPU")
    );
    assert_eq!(
        line.fix,
        "slimllm audio release --force from another terminal if the owner is stuck"
    );
}

#[test]
fn stale_lease_warns_and_is_removed() {
    let temp = tempdir().unwrap();
    let paths = paths(temp.path());
    fs::create_dir_all(paths.data_dir()).unwrap();
    let stale = Lease {
        format_version: 1,
        owner: "audio".into(),
        pid: u32::MAX,
        pid_name: None,
        model: "stale-model".into(),
        restart_engine: false,
        since: 0,
        child_pid: None,
        child_name: None,
    };
    write_lease(&paths, &stale).unwrap();

    let line = lease_line(&paths);

    assert!(matches!(line.level, Level::Warn));
    assert!(line.detail.contains("stale-model"));
    assert_eq!(line.fix, "");
    assert!(!lease_file(&paths).exists());
}

#[test]
fn stale_lease_that_stopped_the_engine_says_how_to_get_it_back() {
    let temp = tempdir().unwrap();
    let paths = paths(temp.path());
    fs::create_dir_all(paths.data_dir()).unwrap();
    let stale = Lease {
        pid: u32::MAX,
        pid_name: None,
        restart_engine: true,
        ..Lease::for_this_process("stale-model")
    };
    write_lease(&paths, &stale).unwrap();

    // The check removed the file, so `audio release` would find nothing to restart.
    assert_eq!(lease_line(&paths).fix, "slimllm start");
}

#[test]
fn no_lease_is_reported_free() {
    let temp = tempdir().unwrap();
    let line = lease_line(&paths(temp.path()));

    assert!(matches!(line.level, Level::Ok));
    assert_eq!(line.detail, "free");
}

#[tokio::test]
async fn audio_never_set_up_does_not_fail_the_report() {
    let temp = tempfile::tempdir().unwrap();
    let mut ctx = context(temp.path(), temp.path(), "definitely-not-ffmpeg");
    ctx.config.audio.models_dir = None;
    let mut report = super::Report {
        failed: 0,
        warned: 0,
    };
    let manifest = manifest(1, &"0".repeat(64), false);
    super::check_enabled(&ctx, &mut report, true, Ok(manifest), true).await;
    assert_eq!(report.failed, 0);
}

#[test]
fn images_lease_names_images_and_its_release_command() {
    let temp = tempdir().unwrap();
    let paths = paths(temp.path());
    fs::create_dir_all(paths.data_dir()).unwrap();
    let mut lease = Lease::new(slimllm_core::engine::lease::Owner::Images, "flux");
    lease.child_pid = Some(std::process::id());
    write_lease(&paths, &lease).unwrap();

    let line = lease_line(&paths);

    assert!(line.detail.contains("held by Images"), "{}", line.detail);
    assert!(line.detail.contains("engine pid"), "{}", line.detail);
    assert!(line.fix.starts_with("slimllm image release --force"));
}
