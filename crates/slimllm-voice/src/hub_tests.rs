use super::*;

#[test]
fn hub_entries_suggest_the_three_needed_models_and_flag_the_gated_one() {
    let tmp = tempfile::tempdir().unwrap();
    let rows = hub_entries(
        &tmp.path().join("m"),
        &tmp.path().join("d"),
        &Places::default(),
    );
    let mut suggested: Vec<_> = rows
        .iter()
        .filter(|r| r.suggested)
        .map(|r| r.id.as_str())
        .collect();
    suggested.sort_unstable();
    assert_eq!(suggested, ["moonshine-base-en", "pocket-tts", "silero-vad"]);
    let gated = rows.iter().find(|r| r.id == "pocket-tts-cloning").unwrap();
    assert_eq!(gated.availability, Availability::NeedsSignIn);
    let vad = rows.iter().find(|r| r.id == "silero-vad").unwrap();
    assert_eq!(
        vad.availability,
        Availability::Download {
            bytes_left: 1_288_203
        }
    );
    assert!(rows.iter().all(|r| r.kind == Kind::Voice));
}

#[test]
fn hub_entries_show_a_complete_folder_as_ready_and_a_partial_one_as_a_download() {
    let tmp = tempfile::tempdir().unwrap();
    let models = tmp.path().join("m");
    let vad = Manifest::built_in()
        .unwrap()
        .model("silero-vad")
        .unwrap()
        .clone();
    let dir = models.join(&vad.dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::File::create(dir.join(&vad.files[0].path))
        .unwrap()
        .set_len(vad.files[0].bytes)
        .unwrap();
    let rows = hub_entries(&models, &tmp.path().join("d"), &Places::default());
    let ready = rows.iter().find(|r| r.id == "silero-vad").unwrap();
    assert_eq!(ready.availability, Availability::Ready);
    assert_eq!(ready.place.as_ref().unwrap().path, dir);
    let other = rows.iter().find(|r| r.id == "moonshine-base-en").unwrap();
    assert!(matches!(other.availability, Availability::Download { .. }));
}
