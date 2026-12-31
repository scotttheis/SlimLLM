use std::fs;
use std::time::Duration;

use super::*;

fn put(folder: &Path, name: &str, card: &str) {
    fs::write(folder.join(format!("{name}.glb")), "clothes").unwrap();
    fs::write(folder.join(format!("{name}.json")), card).unwrap();
}

fn names(closet: &Closet) -> Vec<&str> {
    closet.outfits.iter().map(|o| o.name.as_str()).collect()
}

#[test]
fn an_avatar_has_its_own_closet_or_the_one_it_shares() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let of = |name: &str| {
        let found = folder(&dir.join(format!("{name}.vrm")))?;
        Some(found.file_name()?.to_str()?.to_owned())
    };
    assert_eq!(of("Kora"), None);
    fs::create_dir(dir.join("Kora.closet")).unwrap();
    fs::write(dir.join("Kyle.closet"), "a file").unwrap();
    fs::create_dir(dir.join("Seed")).unwrap();
    for name in ["Kora", "Kora Body Paint", "kora skin"] {
        assert_eq!(of(name).as_deref(), Some("Kora.closet"), "{name}");
    }
    for name in ["Korah", "Kor", "My Kora", "Kyle", "Seed"] {
        assert_eq!(of(name), None, "{name}");
    }
    fs::create_dir(dir.join("Kora Body.closet")).unwrap();
    assert_eq!(of("Kora Body Paint").as_deref(), Some("Kora Body.closet"));
    fs::create_dir(dir.join("kora body paint.closet")).unwrap();
    let own = of("Kora Body Paint");
    assert_eq!(own.as_deref(), Some("kora body paint.closet"));
    assert_eq!(of("Kora").as_deref(), Some("Kora.closet"));
}

#[test]
fn cards_are_read_by_the_rules() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let yoga = r#"{"name": " Yoga\nnow\u0007 ", "hints": ["gym", " ", "work\tout"],
        "hide": ["top", "skirt"], "color": 7}"#;
    put(dir, "b", &format!("\u{feff}{yoga}"));
    put(dir, "pajamas", r#"{"name": "  "}"#);
    put(dir, "Coat", "{}");
    let hints: Vec<String> = (0..15)
        .map(|at| format!("{at}{}", "x".repeat(60)))
        .collect();
    let long = serde_json::json!({ "name": "Z".repeat(60), "hints": hints });
    put(dir, "long", &long.to_string());
    fs::write(dir.join("notes.txt"), "").unwrap();
    fs::create_dir(dir.join("old.glb")).unwrap();

    let closet = read(dir);
    assert!(closet.problems.is_empty(), "{:?}", closet.problems);
    let long = "Z".repeat(40);
    assert_eq!(names(&closet), ["Coat", "pajamas", "Yoga now", &long]);
    let yoga = &closet.outfits[2];
    assert_eq!(yoga.hints, ["gym", "work out"]);
    assert_eq!(yoga.hide, ["top", "skirt"]);
    assert_eq!(yoga.file, dir.join("b.glb"));
    let hints = &closet.outfits[3].hints;
    assert_eq!(hints.len(), 12);
    assert!(hints.iter().all(|hint| hint.chars().count() == 40));
}

#[test]
fn a_bad_outfit_is_told_and_the_others_stay() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    put(dir, "Yoga", "{}");
    put(dir, "a broken", "{");
    put(dir, "b twice", r#"{"name": "good"}"#);
    put(dir, "c twice", r#"{"name": "GOOD"}"#);
    put(dir, "d usual", r#"{"name": "everyday"}"#);
    put(dir, "e big", &" ".repeat(65 * 1024));
    put(dir, "f huge", "{}");
    let huge = fs::File::create(dir.join("f huge.glb")).unwrap();
    huge.set_len(MAX_CLOTHES + 1).unwrap();
    fs::write(dir.join("g alone.glb"), "").unwrap();
    fs::write(dir.join("h alone.json"), "{}").unwrap();

    let closet = read(dir);
    assert_eq!(names(&closet), ["good", "Yoga"]);
    let expected = [
        ("a broken.json", "cannot read it"),
        ("c twice.glb", "another outfit is called good too"),
        ("d usual.json", "Everyday"),
        ("e big.json", "64 KB"),
        ("f huge.glb", "60 MB"),
        ("g alone.glb", "there is no g alone.json beside it"),
        ("h alone.json", "there is no h alone.glb beside it"),
    ];
    assert_eq!(closet.problems.len(), expected.len());
    for (problem, (file, why)) in closet.problems.iter().zip(expected) {
        assert!(
            problem.starts_with(&format!("{file} was skipped: ")),
            "{problem}"
        );
        assert!(problem.contains(why) && problem.ends_with('.'), "{problem}");
    }
}

#[test]
fn a_closet_holds_thirty_two() {
    let dir = tempfile::tempdir().unwrap();
    for at in 0..34 {
        put(dir.path(), &format!("{at:02}"), "{}");
    }
    let closet = read(dir.path());
    assert_eq!((closet.outfits.len(), closet.problems.len()), (32, 2));
    assert!(closet.problems[0].starts_with("32.glb was skipped"));
    assert_eq!(read(&dir.path().join("none")), Closet::default());
}

#[test]
fn a_change_in_the_closet_is_a_change_of_the_avatar() {
    let dir = tempfile::tempdir().unwrap();
    let vrm = dir.path().join("Kora skin.vrm");
    assert_eq!(newest(&vrm), None);
    fs::write(&vrm, "").unwrap();
    let old = SystemTime::now() - Duration::from_secs(3600);
    let file = fs::File::options().write(true).open(&vrm).unwrap();
    file.set_modified(old).unwrap();
    let alone = newest(&vrm).unwrap();
    let closet = dir.path().join("Kora.closet");
    fs::create_dir(&closet).unwrap();
    let empty = newest(&vrm).unwrap();
    assert!(empty > alone);
    std::thread::sleep(Duration::from_millis(30));
    put(&closet, "Yoga", "{}");
    let added = newest(&vrm).unwrap();
    assert!(added > empty);
    let card = fs::File::options()
        .write(true)
        .open(closet.join("Yoga.json"));
    let later = SystemTime::now() + Duration::from_secs(60);
    card.unwrap().set_modified(later).unwrap();
    assert!(newest(&vrm).unwrap() > added);
}

#[test]
fn a_card_says_when_its_shoes_are_flat() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    put(dir, "a", r#"{"feet": " Flat "}"#);
    put(dir, "b", r#"{"feet": "heels"}"#);
    put(dir, "c", "{}");
    let flat: Vec<bool> = read(dir).outfits.iter().map(|o| o.flat).collect();
    assert_eq!(flat, [true, false, false]);
}

#[test]
fn a_card_may_say_how_its_cloth_sways() {
    let dir = tempfile::tempdir().unwrap();
    let put = |name: &str, text: &str| std::fs::write(dir.path().join(name), text).unwrap();
    put("School.glb", "x");
    put(
        "School.json",
        r#"{"sway": {"sway_tie_1": {"stiffness": 0.5, "gravityPower": 0.3}}}"#,
    );
    put("Work.glb", "x");
    put(
        "Work.json",
        r#"{"sway": {"sway_tie_1": {"stiffnes": 0.5}}}"#,
    );
    let closet = read(dir.path());
    let [school] = &closet.outfits[..] else {
        panic!("one is good: {closet:?}");
    };
    let told = school.sway["sway_tie_1"];
    assert_eq!((told.stiffness, told.gravity_power), (Some(0.5), Some(0.3)));
    assert_eq!((told.drag_force, told.hit_radius), (None, None));
    assert!(
        closet.problems[0].contains("stiffnes"),
        "a misspelt word is told"
    );
}
