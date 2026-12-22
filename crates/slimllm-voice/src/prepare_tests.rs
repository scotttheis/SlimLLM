use super::*;

struct FakeEncoder {
    calls: Vec<usize>,
    fail: bool,
}

impl FakeEncoder {
    fn new() -> Self {
        Self {
            calls: Vec::new(),
            fail: false,
        }
    }
}

impl VoiceEncoder for FakeEncoder {
    fn encode_to_file(&mut self, pcm: &[f32], out: &Path) -> Result<()> {
        self.calls.push(pcm.len());
        if self.fail {
            return Err(VoiceError::Model("encoder broke".into()));
        }
        std::fs::write(out, b"voice").map_err(|source| VoiceError::Io {
            path: out.to_path_buf(),
            source,
        })
    }
}

fn write_wav(path: &Path, rate: u32, seconds: f32) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).expect("create");
    for i in 0..(seconds * rate as f32) as usize {
        writer
            .write_sample(((i % 50) as i16 - 25) * 200)
            .expect("sample");
    }
    writer.finalize().expect("finalize");
}

fn options() -> Options {
    Options {
        name: None,
        force: false,
        model_revision: "rev1".into(),
    }
}

#[test]
fn a_folder_is_prepared_named_after_its_files_and_the_source_is_untouched() {
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("src");
    std::fs::create_dir(&src).expect("mkdir");
    write_wav(&src.join("Female Woman01.wav"), 24_000, 5.0);
    write_wav(&src.join("MaleMan01.WAV"), 16_000, 4.0);
    std::fs::write(src.join("MaleMan01.reference.txt"), "ignored").expect("txt");
    let before = sha256_file(&src.join("MaleMan01.WAV")).expect("hash");

    let voices = dir.path().join("voices");
    let mut encoder = FakeEncoder::new();
    let outcomes = prepare(
        std::slice::from_ref(&src),
        &voices,
        &mut encoder,
        &options(),
    )
    .expect("prepare");
    assert_eq!(
        outcomes,
        vec![
            Outcome::Prepared {
                name: "Female_Woman01".into()
            },
            Outcome::Prepared {
                name: "MaleMan01".into()
            },
        ]
    );
    assert_eq!(list_prepared(&voices), ["Female_Woman01", "MaleMan01"]);
    assert_eq!(
        sha256_file(&src.join("MaleMan01.WAV")).expect("hash"),
        before
    );
    // 4 s at 16 kHz was resampled to 24 kHz before encoding.
    assert!(
        (encoder.calls[1] as i64 - 96_000).abs() < 50,
        "{:?}",
        encoder.calls
    );
}

#[test]
fn metadata_records_the_source_hash_revision_and_seconds() {
    let dir = tempfile::tempdir().expect("tempdir");
    let wav = dir.path().join("a.wav");
    write_wav(&wav, 24_000, 12.0);
    let voices = dir.path().join("v");
    let mut encoder = FakeEncoder::new();
    prepare(
        std::slice::from_ref(&wav),
        &voices,
        &mut encoder,
        &options(),
    )
    .expect("prepare");
    let meta: VoiceMetadata =
        serde_json::from_str(&std::fs::read_to_string(voices.join("a.json")).expect("json"))
            .expect("parse");
    assert_eq!(meta.name, "a");
    assert_eq!(meta.model_revision, "rev1");
    assert_eq!(meta.seconds_used, "10.0", "only the first 10 s are used");
    assert_eq!(meta.source_sha256, sha256_file(&wav).expect("hash"));
    assert_eq!(encoder.calls, vec![240_000]);
}

#[test]
fn existing_voices_are_kept_unless_forced() {
    let dir = tempfile::tempdir().expect("tempdir");
    let wav = dir.path().join("a.wav");
    write_wav(&wav, 24_000, 4.0);
    let voices = dir.path().join("v");
    let mut encoder = FakeEncoder::new();
    prepare(
        std::slice::from_ref(&wav),
        &voices,
        &mut encoder,
        &options(),
    )
    .expect("first");
    let again = prepare(
        std::slice::from_ref(&wav),
        &voices,
        &mut encoder,
        &options(),
    )
    .expect("second");
    assert_eq!(again, vec![Outcome::Exists { name: "a".into() }]);
    assert_eq!(encoder.calls.len(), 1);
    let forced = Options {
        force: true,
        ..options()
    };
    let outcomes = prepare(&[wav], &voices, &mut encoder, &forced).expect("forced");
    assert_eq!(outcomes, vec![Outcome::Prepared { name: "a".into() }]);
    assert_eq!(encoder.calls.len(), 2);
}

#[test]
fn bad_files_are_skipped_with_a_reason_and_the_batch_continues() {
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("src");
    std::fs::create_dir(&src).expect("mkdir");
    std::fs::write(src.join("a.mp3"), b"x").expect("mp3");
    write_wav(&src.join("b_short.wav"), 24_000, 1.0);
    std::fs::write(src.join("c_broken.wav"), b"not a wav").expect("broken");
    write_wav(&src.join("d_good.wav"), 24_000, 4.0);
    write_wav(&src.join("bad name!.wav"), 24_000, 4.0);
    let mut encoder = FakeEncoder::new();
    let outcomes =
        prepare(&[src], &dir.path().join("v"), &mut encoder, &options()).expect("prepare");
    let reasons: Vec<String> = outcomes
        .iter()
        .map(|o| match o {
            Outcome::Skipped { source, reason } => {
                format!(
                    "{}: {reason}",
                    source.file_name().expect("name").to_string_lossy()
                )
            }
            other => format!("{other:?}"),
        })
        .collect();
    assert!(reasons[0].starts_with("a.mp3: not a .wav"), "{reasons:?}");
    assert!(reasons[1].contains("only 1.0 s"), "{reasons:?}");
    assert!(
        reasons[2].starts_with("bad name!.wav: the file name"),
        "{reasons:?}"
    );
    assert!(reasons[3].starts_with("c_broken.wav:"), "{reasons:?}");
    assert_eq!(
        outcomes[4],
        Outcome::Prepared {
            name: "d_good".into()
        }
    );
}

#[test]
fn an_encoder_failure_leaves_no_half_written_voice() {
    let dir = tempfile::tempdir().expect("tempdir");
    let wav = dir.path().join("a.wav");
    write_wav(&wav, 24_000, 4.0);
    let voices = dir.path().join("v");
    let mut encoder = FakeEncoder::new();
    encoder.fail = true;
    let outcomes = prepare(&[wav], &voices, &mut encoder, &options()).expect("prepare");
    assert!(
        matches!(&outcomes[0], Outcome::Skipped { reason, .. } if reason.contains("encoder broke"))
    );
    assert!(list_prepared(&voices).is_empty());
    assert!(!voices.join("a.json").exists());
}

#[test]
fn name_needs_exactly_one_file_and_missing_sources_are_errors() {
    let dir = tempfile::tempdir().expect("tempdir");
    let a = dir.path().join("a.wav");
    let b = dir.path().join("b.wav");
    write_wav(&a, 24_000, 4.0);
    write_wav(&b, 24_000, 4.0);
    let named = Options {
        name: Some("mine".into()),
        ..options()
    };
    let mut encoder = FakeEncoder::new();
    assert!(prepare(&[a.clone(), b], &dir.path().join("v"), &mut encoder, &named).is_err());
    let one = prepare(&[a], &dir.path().join("v"), &mut encoder, &named).expect("one");
    assert_eq!(
        one,
        vec![Outcome::Prepared {
            name: "mine".into()
        }]
    );
    let missing = prepare(
        &[dir.path().join("nope")],
        &dir.path().join("v"),
        &mut encoder,
        &options(),
    );
    assert!(matches!(missing, Err(VoiceError::Missing { .. })));
}
