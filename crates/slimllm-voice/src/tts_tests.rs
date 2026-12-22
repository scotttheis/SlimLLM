use super::*;

fn chunks(count: usize) -> impl Iterator<Item = std::result::Result<Vec<f32>, String>> {
    (0..count).map(|_| Ok(vec![0.1_f32; 480]))
}

#[test]
fn pump_stops_within_one_chunk_of_cancel() {
    let cancel = Cancel::new();
    let mut heard = 0;
    let done = pump(chunks(10), &cancel, &mut |_| {
        heard += 1;
        if heard == 3 {
            cancel.set();
        }
    })
    .unwrap();
    assert!(!done);
    assert_eq!(heard, 3, "no chunk after the cancel was delivered");
}

#[test]
fn pump_delivers_everything_when_not_cancelled() {
    let mut total = 0;
    let done = pump(chunks(4), &Cancel::new(), &mut |c| total += c.len()).unwrap();
    assert!(done);
    assert_eq!(total, 4 * 480);
}

#[test]
fn pump_reports_a_failed_chunk_as_a_model_error() {
    let items = vec![Ok(vec![0.0]), Err("boom".to_string())].into_iter();
    let error = pump(items, &Cancel::new(), &mut |_| {}).unwrap_err();
    assert!(matches!(error, VoiceError::Model(m) if m == "boom"));
}

#[test]
fn find_voice_prefers_prepared_voices_and_refuses_odd_names() {
    let mine = tempfile::tempdir().unwrap();
    let stock = tempfile::tempdir().unwrap();
    std::fs::write(mine.path().join("Ann.safetensors"), b"x").unwrap();
    std::fs::write(stock.path().join("Ann.safetensors"), b"y").unwrap();
    std::fs::write(stock.path().join("alba.safetensors"), b"z").unwrap();
    let ann = find_voice("Ann", mine.path(), stock.path()).unwrap();
    assert!(ann.starts_with(mine.path()));
    let alba = find_voice("alba", mine.path(), stock.path()).unwrap();
    assert!(alba.starts_with(stock.path()));
    for bad in ["nobody", "", "../Ann", "a/b", "C:x", ".hidden"] {
        assert!(
            matches!(
                find_voice(bad, mine.path(), stock.path()),
                Err(VoiceError::UnknownVoice(_))
            ),
            "{bad}"
        );
    }
}
