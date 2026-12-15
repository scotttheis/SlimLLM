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
    l[3].suggested = true;
    suggest(&mut l, vram);
    assert!(l[3].suggested, "audio left alone");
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
