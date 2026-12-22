use super::*;
use crate::models::tests::entry;

fn list() -> Vec<Entry> {
    vec![
        entry("large", Kind::Chat, Some(20_000)),
        entry("small", Kind::Chat, Some(4_000)),
        entry("medium", Kind::Chat, Some(10_000)),
        entry("tts", Kind::Audio, None),
    ]
}

fn picked(vram: Option<u64>) -> Vec<String> {
    let mut l = list();
    suggest(&mut l, vram);
    assert!(
        !l[3].suggested,
        "models without a memory estimate are not suggested"
    );
    let mut ids: Vec<String> = l
        .iter()
        .filter(|e| e.kind == Kind::Chat && e.suggested)
        .map(|e| e.id.clone())
        .collect();
    ids.sort();
    ids
}

#[test]
fn eight_gb_suggests_small() {
    assert_eq!(picked(Some(8 * 1024)), vec!["small"]);
}

#[test]
fn twelve_gb_suggests_medium_and_small() {
    assert_eq!(picked(Some(12 * 1024)), vec!["medium", "small"]);
}

#[test]
fn twenty_four_gb_suggests_large_and_medium() {
    assert_eq!(picked(Some(24 * 1024)), vec!["large", "medium"]);
}

#[test]
fn unknown_memory_suggests_the_smallest() {
    assert_eq!(picked(None), vec!["small"]);
    assert_eq!(picked(Some(1024)), vec!["small"]);
}

fn all_kinds() -> Vec<Entry> {
    let mut entries = Vec::new();
    for (kind, prefix) in [
        (Kind::Chat, "chat"),
        (Kind::Audio, "audio"),
        (Kind::Voice, "voice"),
        (Kind::Image, "image"),
    ] {
        if kind == Kind::Voice {
            for name in ["tts", "vad"] {
                entries.push(entry(&format!("{prefix}-{name}"), kind, Some(0)));
            }
        } else {
            for (tier, memory) in [
                ("small", Some(4 * 1024)),
                ("medium", Some(12 * 1024)),
                ("large", Some(20 * 1024)),
            ] {
                entries.push(entry(&format!("{prefix}-{tier}"), kind, memory));
            }
        }
        let mut unknown = entry(&format!("{prefix}-unknown"), kind, None);
        unknown.suggested = true;
        entries.push(unknown);
    }
    entries
}

#[test]
fn every_kind_uses_the_same_eight_twenty_four_and_unknown_memory_rule() {
    for (vram, suffixes) in [
        (Some(8 * 1024), vec!["small"]),
        (Some(24 * 1024), vec!["large", "medium"]),
        (None, vec!["small"]),
    ] {
        let mut entries = all_kinds();
        suggest(&mut entries, vram);
        for (kind, prefix) in [
            (Kind::Chat, "chat"),
            (Kind::Audio, "audio"),
            (Kind::Voice, "voice"),
            (Kind::Image, "image"),
        ] {
            let mut picked: Vec<String> = entries
                .iter()
                .filter(|model| model.kind == kind && model.suggested)
                .map(|model| model.id.clone())
                .collect();
            let expected_suffixes = if kind == Kind::Voice {
                vec!["tts", "vad"]
            } else {
                suffixes.clone()
            };
            let mut expected: Vec<String> = expected_suffixes
                .iter()
                .map(|suffix| format!("{prefix}-{suffix}"))
                .collect();
            picked.sort();
            expected.sort();
            assert_eq!(picked, expected, "{prefix} with {vram:?} graphics memory");
            assert!(
                !entries
                    .iter()
                    .find(|model| model.id == format!("{prefix}-unknown"))
                    .unwrap()
                    .suggested,
                "{prefix} without an estimate stays out of the suggestions"
            );
        }
    }
}
