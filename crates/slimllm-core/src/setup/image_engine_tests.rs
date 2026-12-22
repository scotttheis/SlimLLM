use std::io::{Cursor, Write};

use zip::write::SimpleFileOptions;

use super::*;

fn temp_paths(root: &Path) -> AppPaths {
    AppPaths::from_roots(
        root.join("config"),
        root.join("data"),
        Some(root.join("models")),
    )
}

fn zip_of(entries: &[&str]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for name in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(b"x").unwrap();
    }
    writer.finish().unwrap().into_inner()
}

#[test]
fn only_the_server_libraries_and_licences_are_unpacked() {
    let temp = tempfile::tempdir().unwrap();
    let archive = temp.path().join("sd.zip");
    let program = image_program_name();
    std::fs::write(
        &archive,
        zip_of(&[program, "a.dll", "LICENSE.txt", "sd-cli.exe", "run.bat"]),
    )
    .unwrap();
    let dir = temp.path().join("sd");
    unpack(&[archive], &dir, "test", program, image_wanted_file).unwrap();
    assert!(dir.join(program).is_file());
    assert!(dir.join("a.dll").is_file());
    assert!(dir.join("LICENSE.txt").is_file());
    assert!(!dir.join("sd-cli.exe").exists());
    assert!(!dir.join("run.bat").exists());
}

fn put(path: &Path) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, b"x").unwrap();
}

#[test]
fn lookup_goes_config_then_package_then_install() {
    let temp = tempfile::tempdir().unwrap();
    let paths = temp_paths(temp.path());
    let parts = crate::setup::parts();
    let exe_dir = temp.path().join("app");
    let custom = temp.path().join("mine").join("sd-server-custom");
    let packaged = exe_dir.join("image-engine").join(image_program_name());
    let dir = image_engine_dir(&paths, parts);
    let installed = dir.join(image_program_name());
    put(&custom);
    put(&packaged);
    put(&installed);
    put(&dir.join(STAMP));
    let mut config = Config::default();
    config.images.engine = Some(custom.clone());
    let find = |c: &Config| find_image_engine(c, &paths, parts, &exe_dir);
    assert_eq!(find(&config), Some(custom.clone()));
    std::fs::remove_file(&custom).unwrap();
    assert_eq!(find(&config), Some(packaged.clone()));
    std::fs::remove_file(&packaged).unwrap();
    assert_eq!(find(&config), Some(installed.clone()));
    std::fs::remove_file(&installed).unwrap();
    assert_eq!(find(&config), None);
}

#[tokio::test]
async fn a_platform_without_an_asset_says_so() {
    let temp = tempfile::tempdir().unwrap();
    let paths = temp_paths(temp.path());
    let client = reqwest::Client::new();
    let error = install_image_engine(
        &paths,
        crate::setup::parts(),
        "linux-x86_64",
        &client,
        &Cancel::default(),
        &|_| {},
    )
    .await
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("Images is not available on this system yet"),
        "{error}"
    );
}
