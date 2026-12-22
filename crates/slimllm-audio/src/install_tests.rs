use super::*;

#[test]
fn an_empty_models_folder_offers_downloads_with_one_default() {
    let tmp = tempfile::tempdir().unwrap();
    let rows = catalog(&tmp.path().join("models"), &tmp.path().join("data"));
    let defaults: Vec<_> = rows.iter().filter(|r| r.default).collect();
    assert_eq!(defaults.len(), 1);
    assert_eq!(defaults[0].id, "kokoro-82m");
    assert_eq!(defaults[0].availability, Availability::Download);
    // Models without a file list or without an engine are shown but cannot be clicked.
    assert!(
        rows.iter()
            .any(|r| matches!(r.availability, Availability::Unavailable(_)))
    );
}

#[test]
fn a_registered_own_folder_is_listed_as_installed() {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let dir = tmp.path().join("Mine");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("config.json"), r#"{"model_type":"vibevoice"}"#).unwrap();
    std::fs::write(dir.join("model.safetensors"), b"x").unwrap();
    std::fs::write(dir.join("tokenizer.json"), b"{}").unwrap();
    crate::own_models::add(&data, &dir, Some("Mine")).unwrap();
    let rows = catalog(&tmp.path().join("models"), &data);
    let mine = rows.iter().find(|r| r.own).unwrap();
    assert_eq!(mine.id, "own-mine");
    assert_eq!(mine.availability, Availability::Installed);
}

#[tokio::test]
async fn installing_an_unknown_model_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let error = install(
        "no-such-model",
        tmp.path(),
        tmp.path(),
        &reqwest::Client::new(),
        &Cancel::new(),
        &|_| {},
    )
    .await
    .unwrap_err();
    assert!(matches!(error, AudioError::UnknownModel(_)), "{error}");
}
