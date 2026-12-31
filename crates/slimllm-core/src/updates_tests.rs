use std::io::{Read, Write};

use serde_json::json;

use super::*;

fn release(tag: &str, asset: &str) -> Value {
    json!({
        "tag_name": tag,
        "body": "Fixed things.",
        "html_url": "https://example.invalid/release",
        "assets": [{
            "name": asset,
            "browser_download_url": "https://example.invalid/u.zip",
            "size": 12,
            "digest": "sha256:ABCD"
        }]
    })
}

fn asset(version: &str) -> String {
    format!("slimllm-{version}-{}-update.zip", std::env::consts::OS)
}

#[test]
fn only_a_later_version_counts() {
    assert!(newer("v0.2.0", "0.1.0"));
    assert!(newer("0.10.0", "0.9.9"));
    for (latest, current) in [("v0.1.0", "0.1.0"), ("0.0.9", "0.1.0"), ("next", "0.1.0")] {
        assert!(!newer(latest, current), "{latest}");
    }
}

#[test]
fn the_v1_0_0_tag_is_1_0_0() {
    assert!(newer("v1.0.0", "0.9.9"));
    assert!(!newer("v1.0.0", "1.0.0"));
}

#[test]
fn a_beta_tag_parses_and_sorts_below_its_release() {
    assert!(newer("v0.1.0-beta.1", "0.0.9"));
    assert!(newer("v0.1.0", "0.1.0-beta.1"));
    assert!(
        !newer("v0.1.0-beta.2", "0.1.0-beta.1"),
        "same numbers: not newer"
    );
    assert!(!newer("v0.1.0-beta.1", "0.1.0"));
    assert!(!newer("v0.1.0-beta.1", "0.2.0"));
    // A pre-release is still never offered (the flag), even when its numbers are higher.
    let mut beta = release("v0.2.0-beta.1", &asset("0.2.0-beta.1"));
    beta["prerelease"] = json!(true);
    assert!(offer_from(&beta, "0.1.0").is_none());
}

#[test]
fn an_offer_needs_a_newer_finished_release() {
    let offer = offer_from(&release("v0.2.0", &asset("0.2.0")), "0.1.0").unwrap();
    assert_eq!(offer.version, "0.2.0");
    assert_eq!(offer.sha256, "abcd");
    assert_eq!(offer.notes, "Fixed things.");
    assert!(offer_from(&release("v0.1.0", &asset("0.1.0")), "0.1.0").is_none());
    assert!(offer.can_install());
    let mut draft = release("v0.2.0", &asset("0.2.0"));
    draft["prerelease"] = json!(true);
    assert!(offer_from(&draft, "0.1.0").is_none());
}

#[tokio::test]
async fn an_empty_feed_asks_nobody() {
    let client = crate::setup::download_client().unwrap();
    assert_eq!(check(&client, "", "0.1.0").await, Ok(None));
}

#[tokio::test]
async fn a_release_without_a_file_for_this_computer_is_told_but_not_installed() {
    let offer = offer_from(&release("v0.2.0", "something-else.zip"), "0.1.0").unwrap();
    assert_eq!(offer.page, "https://example.invalid/release");
    assert!(!offer.can_install());
    let tmp = tempfile::tempdir().unwrap();
    let client = crate::setup::download_client().unwrap();
    let staging = tmp.path().join("staging");
    let done = install(
        &client,
        &offer,
        tmp.path(),
        &staging,
        &Cancel::new(),
        &|_| {},
    )
    .await;
    assert!(done.unwrap_err().contains("no update file"));
    assert!(!staging.exists());
    // A file GitHub gives no checksum for counts as none.
    let mut unchecked = release("v0.2.0", &asset("0.2.0"));
    unchecked["assets"][0]["digest"] = Value::Null;
    assert!(!offer_from(&unchecked, "0.1.0").unwrap().can_install());
}

#[test]
fn the_program_starts_again_with_what_it_was_started_with() {
    let tmp = tempfile::tempdir().unwrap();
    let program = tmp.path().join("slimllm");
    let args = || ["gui".into(), "--url".into(), "x".into()];
    let command = restart_command(&program, args());
    assert_eq!(command.get_program(), program.as_os_str());
    assert_eq!(command.get_args().count(), 3);
    let script = tmp.path().join(START_SCRIPT);
    std::fs::write(&script, "").unwrap();
    let command = restart_command(&program, args());
    let expected = if cfg!(target_os = "linux") {
        &script
    } else {
        &program
    };
    assert_eq!(command.get_program(), expected.as_os_str());
}

#[cfg(unix)]
#[test]
fn new_programs_can_be_run() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let (files, zip) = (tmp.path().join("files"), tmp.path().join("u.zip"));
    let program = tmp.path().join("app");
    std::fs::create_dir_all(&files).unwrap();
    std::fs::create_dir_all(&program).unwrap();
    std::fs::write(program.join("slimllm"), "old").unwrap();
    archive(&zip, &[("slimllm", "new"), (START_SCRIPT, "new")]);
    let names = unpack(&zip, &files, "slimllm").unwrap();
    swap(&files, &program, &names).unwrap();
    for name in names {
        let file = program.join(name);
        assert_eq!(text(&file), "new");
        let mode = file.metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o111, 0o111);
    }
}

fn archive(path: &Path, files: &[(&str, &str)]) {
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, text) in files {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

fn text(path: &Path) -> String {
    let mut out = String::new();
    std::fs::File::open(path)
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    out
}

#[test]
fn the_new_files_replace_the_old_and_the_old_are_cleaned_up_later() {
    let tmp = tempfile::tempdir().unwrap();
    let (program, files) = (tmp.path().join("app"), tmp.path().join("files"));
    std::fs::create_dir_all(&program).unwrap();
    std::fs::create_dir_all(&files).unwrap();
    let main = "slimllm.exe";
    std::fs::write(program.join(main), "old").unwrap();
    std::fs::write(program.join("keep.cfg"), "mine").unwrap();
    let zip = tmp.path().join("u.zip");
    archive(&zip, &[(main, "new"), ("extra.dll", "added")]);
    let names = unpack(&zip, &files, main).unwrap();
    swap(&files, &program, &names).unwrap();
    assert_eq!(text(&program.join(main)), "new");
    assert_eq!(text(&program.join("extra.dll")), "added");
    let old = program.join(format!("{main}{ASIDE}1"));
    assert_eq!(text(&old), "old");
    remove_leftovers(&program);
    assert!(!old.exists());
    assert_eq!(text(&program.join("keep.cfg")), "mine");
}

#[test]
fn a_failed_swap_puts_the_old_version_back() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("a.exe"), "old").unwrap();
    let files = tmp.path().join("files");
    std::fs::create_dir_all(&files).unwrap();
    std::fs::write(files.join("a.exe"), "new").unwrap();
    // b.exe is missing from the unpacked files, so the second copy fails.
    let names = ["a.exe".to_owned(), "b.exe".to_owned()];
    assert!(swap(&files, tmp.path(), &names).is_err());
    assert_eq!(text(&tmp.path().join("a.exe")), "old");
}

#[test]
fn an_archive_with_folders_or_no_program_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let zip = tmp.path().join("u.zip");
    for files in [
        vec![("slimllm.exe", "x"), ("../evil.exe", "x")],
        vec![("slimllm.exe", "x"), ("run.bat", "x")],
        vec![("other.exe", "x")],
    ] {
        archive(&zip, &files);
        assert!(
            unpack(&zip, tmp.path(), "slimllm.exe").is_err(),
            "{files:?}"
        );
    }
}
