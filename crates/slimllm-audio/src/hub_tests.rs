use super::*;

fn temp() -> (tempfile::TempDir, std::path::PathBuf, std::path::PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let models = tmp.path().join("models");
    let data = tmp.path().join("data");
    (tmp, models, data)
}

#[test]
fn hub_entries_offer_downloads_and_suggest_only_the_default() {
    let (_tmp, models, data) = temp();
    let rows = hub_entries(&models, &data, &Places::default());
    let suggested: Vec<_> = rows.iter().filter(|r| r.suggested).collect();
    assert_eq!(suggested.len(), 1);
    assert_eq!(suggested[0].id, "kokoro-82m");
    let Availability::Download { bytes_left } = suggested[0].availability else {
        panic!(
            "kokoro should be a download, got {:?}",
            suggested[0].availability
        );
    };
    assert_eq!(bytes_left, suggested[0].bytes_total());
    assert!(suggested[0].page.is_some());
    assert!(rows.iter().all(|r| r.kind == Kind::Audio));
    assert!(
        rows.iter()
            .any(|r| matches!(r.availability, Availability::Unavailable(_)))
    );
}

#[test]
fn hub_entries_show_files_waiting_for_conversion_as_a_zero_byte_download() {
    let (_tmp, models, data) = temp();
    let spec = Manifest::built_in()
        .unwrap()
        .model("kokoro-82m")
        .unwrap()
        .clone();
    for file in &spec.files {
        let path = models.join(&spec.dir).join(&file.path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::File::create(&path)
            .unwrap()
            .set_len(file.bytes)
            .unwrap();
    }
    let rows = hub_entries(&models, &data, &Places::default());
    let kokoro = rows.iter().find(|r| r.id == "kokoro-82m").unwrap();
    assert_eq!(
        kokoro.availability,
        Availability::Download { bytes_left: 0 }
    );
    assert_eq!(kokoro.place.as_ref().unwrap().path, models.join(&spec.dir));
}

#[test]
fn hub_entries_list_an_own_model_as_ready() {
    let (tmp, models, data) = temp();
    let dir = tmp.path().join("Mine");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("config.json"), r#"{"model_type":"vibevoice"}"#).unwrap();
    std::fs::write(dir.join("model.safetensors"), b"x").unwrap();
    std::fs::write(dir.join("tokenizer.json"), b"{}").unwrap();
    crate::own_models::add(&data, &dir, Some("Mine")).unwrap();
    let rows = hub_entries(&models, &data, &Places::default());
    let mine = rows.iter().find(|r| r.id == "own-mine").unwrap();
    assert_eq!(mine.availability, Availability::Ready);
    assert_eq!(mine.place.as_ref().unwrap().path, dir);
    assert!(!mine.suggested);
}
