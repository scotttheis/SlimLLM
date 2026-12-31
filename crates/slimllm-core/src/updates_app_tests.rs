use std::io::Write;

use super::*;

const MAIN: &str = "slimllm";

fn archive(path: &Path, files: &[(&str, &str)]) {
    let mut zip = zip::ZipWriter::new(std::fs::File::create(path).unwrap());
    for (name, text) in files {
        let options = zip::write::SimpleFileOptions::default().unix_permissions(0o755);
        zip.start_file(*name, options).unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap();
}

fn whole(version: &str) -> Vec<(&'static str, String)> {
    vec![
        ("SlimLLM.app/Contents/Info.plist", version.to_owned()),
        ("SlimLLM.app/Contents/MacOS/slimllm", version.to_owned()),
        (
            "SlimLLM.app/Contents/Resources/narrators/a.wav",
            version.to_owned(),
        ),
    ]
}

/// An installed app (renamed by its user) and a newer one, unpacked.
fn installed(folder: &Path) -> (PathBuf, PathBuf) {
    let app = folder.join("Applications/My Slim.app");
    let program = app.join("Contents/MacOS");
    std::fs::create_dir_all(&program).unwrap();
    std::fs::write(program.join(MAIN), "old").unwrap();
    std::fs::write(app.join("Contents/gone.txt"), "only in the old one").unwrap();
    let zip = folder.join("u.zip");
    let files = whole("new");
    let files: Vec<_> = files.iter().map(|(n, t)| (*n, t.as_str())).collect();
    archive(&zip, &files);
    let new = unpack(&zip, &folder.join("files"), MAIN).unwrap();
    assert_eq!(bundle(&program), Some(app.clone()));
    (app, new)
}

fn main_of(app: &Path) -> String {
    std::fs::read_to_string(app.join("Contents/MacOS").join(MAIN)).unwrap()
}

fn names(app: &Path) -> usize {
    app.parent().unwrap().read_dir().unwrap().count()
}

#[test]
fn the_whole_app_is_replaced_and_the_old_one_goes_at_the_next_start() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, new) = installed(tmp.path());
    swap(&new, &app, |ready| {
        assert_eq!(main_of(ready), "new");
        Ok(())
    })
    .unwrap();
    assert_eq!(main_of(&app), "new");
    assert!(app.join("Contents/Resources/narrators/a.wav").is_file());
    assert!(!app.join("Contents/gone.txt").exists());
    assert_eq!(names(&app), 2, "the old one is kept until the next start");
    remove_leftovers(&app);
    assert_eq!(names(&app), 1);
    assert_eq!(main_of(&app), "new");
}

#[test]
fn a_new_app_that_fails_its_check_changes_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let (app, new) = installed(tmp.path());
    let error = swap(&new, &app, |_| Err("bad signature".into())).unwrap_err();
    assert_eq!(error, "bad signature");
    assert_eq!(main_of(&app), "old");
    assert_eq!(names(&app), 1);
    // The new app went missing between the check and the exchange.
    let error = swap(&new, &app, |ready| {
        std::fs::remove_dir_all(ready).map_err(|e| e.to_string())
    })
    .unwrap_err();
    assert!(error.contains("still in place"), "{error}");
    assert_eq!(main_of(&app), "old");
    assert_eq!(names(&app), 1);
}

#[cfg(unix)]
#[test]
fn programs_stay_runnable() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().unwrap();
    let (app, new) = installed(tmp.path());
    swap(&new, &app, |_| Ok(())).unwrap();
    let program = app.join("Contents/MacOS").join(MAIN);
    let mode = program.metadata().unwrap().permissions().mode();
    assert_eq!(mode & 0o111, 0o111);
}

#[test]
fn only_one_whole_app_is_accepted() {
    let tmp = tempfile::tempdir().unwrap();
    let zip = tmp.path().join("u.zip");
    let outside = tmp.path().join("evil");
    for extra in [
        "../evil",
        "/evil",
        "SlimLLM.app/../../evil",
        "Other.app/Contents/x",
        "loose.txt",
        "SlimLLM.app\\..\\evil",
    ] {
        let mut files = whole("new");
        files.push((extra, "x".into()));
        let files: Vec<_> = files.iter().map(|(n, t)| (*n, t.as_str())).collect();
        archive(&zip, &files);
        assert!(
            unpack(&zip, &tmp.path().join("files"), MAIN).is_err(),
            "{extra}"
        );
        assert!(!outside.exists(), "{extra}");
    }
    archive(&zip, &[("SlimLLM.app/Contents/Info.plist", "x")]);
    assert!(unpack(&zip, &tmp.path().join("files2"), MAIN).is_err());
}

#[test]
fn a_copy_that_cannot_be_replaced_says_what_to_do() {
    let ready = |path: &str| check_place(Path::new(path));
    let app = "/Applications/SlimLLM.app";
    assert_eq!(
        ready("/Applications/SlimLLM.app/Contents/MacOS"),
        Ok(PathBuf::from(app))
    );
    for read_only in [
        "/Volumes/SlimLLM/SlimLLM.app/Contents/MacOS",
        "/private/var/folders/x/T/AppTranslocation/1-2/d/SlimLLM.app/Contents/MacOS",
    ] {
        assert!(ready(read_only).unwrap_err().contains("Applications"));
    }
    assert!(ready("/home/me/slimllm").unwrap_err().contains("download"));
}
