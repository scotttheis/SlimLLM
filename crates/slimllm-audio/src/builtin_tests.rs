use super::*;
use crate::traits::ModelEntry;

fn qwen_dir(root: &Path) -> PathBuf {
    let dir = root.join("Qwen");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("config.json"),
        r#"{"talker_config":{"spk_id":{"vivian":1,"uncle_fu":2}}}"#,
    )
    .unwrap();
    dir
}

#[test]
fn short_names_come_from_the_list_and_own_models_keep_their_id() {
    assert_eq!(short_name("kokoro-82m"), "Kokoro");
    assert_eq!(short_name("qwen3-tts-1.7b-base"), "Qwen 1.7B · Clone");
    assert_eq!(short_name("my-own"), "my-own");
}

#[test]
fn a_model_rename_is_a_label_and_an_empty_name_restores_the_short_one() {
    let directory = tempfile::tempdir().unwrap();
    let mut names = ModelNames::load(directory.path()).unwrap();
    assert_eq!(names.display("kokoro-82m"), "Kokoro");
    names.rename("kokoro-82m", "Fast reader").unwrap();
    assert_eq!(
        ModelNames::load(directory.path())
            .unwrap()
            .display("kokoro-82m"),
        "Fast reader"
    );
    names.rename("kokoro-82m", "  ").unwrap();
    assert_eq!(names.display("kokoro-82m"), "Kokoro");
}

#[test]
fn built_in_voices_are_saved_once_and_a_deleted_one_stays_deleted() {
    let directory = tempfile::tempdir().unwrap();
    let model = ModelEntry {
        id: "qwen3-tts-1.7b-customvoice".into(),
        engine: "qwen3-tts".into(),
        dir: qwen_dir(directory.path()),
        approx_vram_mb: 0,
    };
    let mut store = NarratorStore::load(directory.path()).unwrap();

    let added = seed_builtin_narrators(directory.path(), &mut store, std::slice::from_ref(&model));
    assert_eq!(added.unwrap(), 2);
    let names: Vec<_> = store.narrators().iter().map(|n| n.name.as_str()).collect();
    assert_eq!(names, ["Qwen Uncle Fu", "Qwen Vivian"]);
    store.delete("Qwen Vivian").unwrap();

    let again = seed_builtin_narrators(directory.path(), &mut store, &[model]);
    assert_eq!(again.unwrap(), 0);
    assert_eq!(store.narrators().len(), 1);
}

#[test]
fn packaged_narrators_keep_user_copies_and_respect_deletion() {
    let bundle = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let wav = bundle.path().join("Man01.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 8000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(wav, spec).unwrap();
    for _ in 0..24_000 {
        writer.write_sample(0_i16).unwrap();
    }
    writer.finalize().unwrap();
    std::fs::write(bundle.path().join("Man01.reference.txt"), "Reference.").unwrap();

    let mut store = NarratorStore::load(data.path()).unwrap();
    store
        .add_from_preset("Man01", "kokoro", "af_heart")
        .unwrap();
    seed_packaged_narrators(data.path(), bundle.path(), &mut store).unwrap();
    assert_eq!(store.narrators().len(), 2);
    let stock = store
        .narrators()
        .iter()
        .find(|n| n.name == "Man01 2")
        .unwrap();
    assert_eq!(stock.engine, "qwen3-tts-clone");
    let VoiceRef::Clip { wav, transcript } = &stock.voice else {
        panic!("expected a reference clip");
    };
    assert_eq!(wav, &data.path().join("audio/packaged-narrators/Man01.wav"));
    assert_eq!(transcript.as_deref(), Some("Reference."));
    assert!(wav.is_file());
    store.delete("Man01 2").unwrap();
    seed_packaged_narrators(data.path(), bundle.path(), &mut store).unwrap();
    assert_eq!(store.narrators().len(), 1);
}

#[test]
fn kokoro_names_give_accent_and_gender() {
    let voice = kokoro_voice("bm_george".into());
    assert_eq!(
        (voice.accent, voice.gender),
        (AccentTag::Uk, GenderTag::Male)
    );
    assert_eq!(pretty("af_heart", "kokoro"), "Heart");
}
