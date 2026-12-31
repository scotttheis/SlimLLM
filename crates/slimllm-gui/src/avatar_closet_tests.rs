use std::collections::BTreeSet;
use std::path::PathBuf;

use eframe::egui;
use slimllm_avatar::look::part_name;
use slimllm_core::window::{AvatarOrder, AvatarReply, MotionOrder, avatar_reply_file};

use super::*;
use crate::avatar_state::{source, tests::settle};
use crate::prefs::Prefs;

/// One triangle for each of `meshes`, held by four bones; a character when `person`.
fn figure(meshes: &[&str], person: bool) -> Vec<u8> {
    let mut bin: Vec<u8> = [0.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]
        .iter()
        .flat_map(|n| n.to_le_bytes())
        .collect(); // points, 0..36
    bin.extend([0; 12]); // all on the hips, 36..48
    bin.extend([255, 0, 0, 0].repeat(3)); // 48..60
    let mut nodes = json!([
        { "name": "hips", "translation": [0, 1, 0], "children": [1, 2] },
        { "name": "head", "translation": [0, 1, 0] },
        { "name": "arm", "translation": [0.2, 0.5, 0], "children": [3] },
        { "name": "forearm", "translation": [0.3, 0, 0] },
    ]);
    let more = meshes.iter().enumerate();
    let more = more.map(|(at, name)| json!({ "name": name, "mesh": at, "skin": 0 }));
    nodes.as_array_mut().unwrap().extend(more);
    let mesh = json!({ "primitives": [{ "attributes":
        { "POSITION": 0, "JOINTS_0": 1, "WEIGHTS_0": 2 } }] });
    let mut root = json!({
        "asset": { "version": "2.0" },
        "buffers": [{ "byteLength": 60 }],
        "bufferViews": [
            { "buffer": 0, "byteLength": 36 },
            { "buffer": 0, "byteOffset": 36, "byteLength": 12 },
            { "buffer": 0, "byteOffset": 48, "byteLength": 12 },
        ],
        "accessors": [
            { "bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3" },
            { "bufferView": 1, "componentType": 5121, "count": 3, "type": "VEC4" },
            { "bufferView": 2, "componentType": 5121, "normalized": true, "count": 3, "type": "VEC4" },
        ],
        "meshes": vec![mesh; meshes.len()],
        "skins": [{ "joints": [0, 1, 2, 3] }],
        "nodes": nodes,
    });
    if person {
        root["extensions"] = json!({ "VRMC_vrm": {
            "meta": { "name": "Tri", "authors": ["Me"] },
            "humanoid": { "humanBones": {
                "hips": { "node": 0 }, "head": { "node": 1 },
                "leftUpperArm": { "node": 2 }, "leftLowerArm": { "node": 3 } } } } });
    }
    let mut text = root.to_string().into_bytes();
    text.resize(text.len().next_multiple_of(4), b' ');
    let mut out = b"glTF".to_vec();
    out.extend(2u32.to_le_bytes());
    out.extend(((28 + text.len() + bin.len()) as u32).to_le_bytes());
    for (kind, data) in [(b"JSON", &text), (b"BIN\0", &bin)] {
        out.extend((data.len() as u32).to_le_bytes());
        out.extend(kind);
        out.extend(data);
    }
    out
}

fn put(folder: &Path, name: &str, clothes: &[u8], card: Value) {
    std::fs::write(folder.join(format!("{name}.glb")), clothes).unwrap();
    std::fs::write(folder.join(format!("{name}.json")), card.to_string()).unwrap();
}

/// `Kora.vrm` and `Kora Two.vrm`, which share a closet with Yoga and Pajamas.
pub(crate) fn home() -> (tempfile::TempDir, PathBuf, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let kora = dir.path().join("Kora.vrm");
    let person = figure(&["body", "top", "shoes"], true);
    std::fs::write(&kora, &person).unwrap();
    std::fs::write(dir.path().join("Kora Two.vrm"), &person).unwrap();
    let closet = dir.path().join("Kora.closet");
    std::fs::create_dir(&closet).unwrap();
    let yoga = json!({ "hints": ["gym", "cozy"], "hide": ["top"] });
    put(&closet, "Yoga", &figure(&["leggings"], false), yoga);
    let pajamas = json!({ "hints": ["bedtime", "Cozy"], "hide": ["top", "shoes"] });
    put(&closet, "Pajamas", &figure(&["trousers"], false), pajamas);
    (dir, kora, closet)
}

/// The parts that are drawn.
fn seen(view: &AvatarView) -> BTreeSet<String> {
    let Now::Shown(_, shown) = &view.now else {
        panic!("no character");
    };
    let model = &shown.model;
    let all = (0..model.parts.len()).filter(|at| !shown.alive.hidden.contains(at));
    all.map(|at| part_name(model, at)).collect()
}

fn set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

const USUAL: [&str; 3] = ["body", "shoes", "top"];
const YOGA: [&str; 3] = ["Yoga leggings", "body", "shoes"];

fn told(view: &mut AvatarView, vrm: &Path, order: AvatarOrder) -> AvatarReply {
    let dir = tempfile::tempdir().unwrap();
    let file = avatar_reply_file(dir.path(), 1);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    settle(view, vrm);
    view.order(dir.path(), 1, order);
    let wanted = source(vrm.to_path_buf());
    view.obey(&egui::Context::default(), Some(&wanted));
    serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap()
}

fn outfit(name: Option<&str>) -> AvatarOrder {
    AvatarOrder::Outfit {
        outfit: name.map(str::to_owned),
    }
}

#[test]
fn a_bad_outfit_stops_neither_the_character_nor_the_good_ones() {
    let (_dir, kora, closet) = home();
    let whole = figure(&["shirt"], false);
    put(&closet, "Cut", &whole[..whole.len() - 70], json!({}));
    put(&closet, "Text", b"nonsense", json!({}));
    let strange = String::from_utf8_lossy(&figure(&["shirt"], false)).into_owned();
    assert!(strange.contains("\"hips\""));
    let mut other = whole.clone();
    let at = whole.windows(6).position(|w| w == b"\"hips\"").unwrap();
    other[at..at + 6].copy_from_slice(b"\"tail\"");
    put(&closet, "Other", &other, json!({}));
    put(&closet, "Hat", &whole, json!({ "hide": ["horns", "top"] }));

    let mut view = AvatarView::default();
    settle(&mut view, &kora);
    assert_eq!(view.error(), None);
    assert_eq!(view.outfit_names(), ["Everyday", "Hat", "Pajamas", "Yoga"]);
    assert_eq!(seen(&view), set(&USUAL));
    let problems = view.closet_problems().to_vec();
    let expected = [
        ("Cut.glb was skipped: ", ""),
        ("Other.glb was skipped: ", "no bone named tail"),
        ("Text.glb was skipped: ", "not a .glb file"),
        ("Hat.json hides 'horns'", "no such part"),
    ];
    assert_eq!(problems.len(), expected.len(), "{problems:?}");
    for (problem, (start, why)) in problems.iter().zip(expected) {
        assert!(problem.starts_with(start), "{problem}");
        assert!(problem.contains(why), "{problem}");
    }
    assert_eq!(view.wear("Hat").as_deref(), Ok("Hat"));
    assert_eq!(seen(&view), set(&["Hat shirt", "body", "shoes"]));
}

#[test]
fn an_outfit_is_found_by_its_name_or_a_hint_of_its_own() {
    let (_dir, kora, _) = home();
    let mut view = AvatarView::default();
    assert!(view.wear("Yoga").is_err(), "nobody is there");
    assert_eq!((view.wearing(), view.closet_words()), ("", None));
    settle(&mut view, &kora);
    assert_eq!(view.wearing(), "Everyday");
    for (name, on) in [
        ("yoga", "Yoga"),
        ("BEDTIME", "Pajamas"),
        ("everyday", "Everyday"),
        (" Gym ", "Yoga"),
        ("", "Everyday"),
    ] {
        assert_eq!(view.wear(name).as_deref(), Ok(on), "{name}");
        assert_eq!(view.wearing(), on);
    }
    view.wear("Yoga").unwrap();
    for name in ["cozy", "coat"] {
        let expected = format!("no outfit named '{name}'; there are: Everyday, Pajamas, Yoga");
        assert_eq!(view.wear(name), Err(expected));
    }
    assert_eq!(view.wearing(), "Yoga");
    let words = view.closet_words().unwrap();
    let list = "Outfits: Everyday (your usual clothes); Pajamas (bedtime, Cozy); Yoga (gym, cozy).";
    assert!(words.contains(list), "{words}");
}

#[test]
fn each_avatar_wears_its_own_choice_again_after_a_restart() {
    let (dir, kora, closet) = home();
    let two = dir.path().join("Kora Two.vrm");
    let ctx = egui::Context::default();
    let mut state = crate::view::tests::state();
    let view = &mut state.avatar_view;
    settle(view, &kora);
    view.wear("Yoga").unwrap();
    settle(view, &two);
    assert_eq!(view.wearing(), "Everyday");
    view.wear("Pajamas").unwrap();
    settle(view, &kora);
    assert_eq!((view.wearing(), seen(view)), ("Yoga", set(&YOGA)));

    let saved = Prefs::capture(&state, &ctx);
    let mut later = crate::view::tests::state();
    saved.apply(&mut later, &ctx);
    let view = &mut later.avatar_view;
    settle(view, &two);
    assert_eq!(view.wearing(), "Pajamas");
    view.wear("Everyday").unwrap();
    let kept = [("Kora".to_owned(), "Yoga".to_owned())];
    assert_eq!(view.worn, kept.into(), "the usual clothes are not written");

    // Gone, it is still remembered; back again, it is put on.
    let away = dir.path().join("away.json");
    std::fs::rename(closet.join("Yoga.json"), &away).unwrap();
    settle(view, &kora);
    assert_eq!((view.wearing(), seen(view)), ("Everyday", set(&USUAL)));
    assert_eq!(view.closet_problems().len(), 1);
    assert_eq!(view.worn["Kora"], "Yoga");
    settle(view, &two);
    std::fs::rename(&away, closet.join("Yoga.json")).unwrap();
    settle(view, &kora);
    assert_eq!(view.wearing(), "Yoga");
}

#[test]
fn a_reset_look_keeps_the_outfit_and_nothing_else() {
    let (_dir, kora, _) = home();
    let mut view = AvatarView::default();
    settle(&mut view, &kora);
    view.wear("Yoga").unwrap();
    let look = |value: Value| AvatarOrder::Look(value);
    let done = told(&mut view, &kora, look(json!({ "hide": ["shoes"] })));
    assert_eq!(done.error, None);
    assert_eq!(seen(&view), set(&["Yoga leggings", "body"]));
    // What was hidden by hand stays so in other clothes.
    view.wear("Everyday").unwrap();
    assert_eq!(seen(&view), set(&["body", "top"]));
    view.wear("Yoga").unwrap();
    told(&mut view, &kora, look(json!({ "reset": true })));
    assert_eq!((view.wearing(), seen(&view)), ("Yoga", set(&YOGA)));
    view.wear("Everyday").unwrap();
    assert_eq!(seen(&view), set(&USUAL));
}

#[test]
fn an_order_changes_the_clothes_of_a_paused_character() {
    let (dir, kora, _) = home();
    let mut view = AvatarView {
        paused: true,
        ..AvatarView::default()
    };
    let all = told(&mut view, &kora, outfit(None));
    assert_eq!(all.data["wearing"], "Everyday");
    assert_eq!(all.data["problems"], json!([]));
    let pajamas = json!({ "name": "Pajamas", "hints": ["bedtime", "Cozy"] });
    assert_eq!(all.data["outfits"][1], pajamas);
    let done = told(&mut view, &kora, outfit(Some("gym")));
    assert_eq!((done.error, &*done.text), (None, "Wearing Yoga now."));
    assert_eq!(done.data["wearing"], "Yoga");
    assert_eq!(seen(&view), set(&YOGA));
    let wrong = told(&mut view, &kora, outfit(Some("armour")));
    assert!(wrong.error.unwrap().contains("there are: Everyday"));

    let now = view.report(Some("Kora"), true);
    assert_eq!(now.outfit, "Yoga");
    assert_eq!(now.outfits, ["Everyday", "Pajamas", "Yoga"]);
    let bare = dir.path().join("Bare.vrm");
    std::fs::copy(&kora, &bare).unwrap();
    let none = told(&mut view, &bare, outfit(None));
    assert_eq!(none.data["outfits"], json!([]));
    assert!(view.report(Some("Bare"), true).outfits.is_empty());
}

#[test]
fn wings_have_buttons_only_while_they_are_worn() {
    let (_dir, kora, closet) = home();
    let mut file = figure(&["wings"], false);
    let at = file.windows(7).position(|name| name == b"forearm").unwrap();
    file[at..at + 7].copy_from_slice(b"Wing_L1");
    // All points hang on it: the first of four joints for each, 24 bytes before the end.
    let joints = file.len() - 24;
    for point in file[joints..joints + 12].chunks_mut(4) {
        point[0] = 3;
    }
    put(&closet, "Demon", &file, json!({}));
    let mut view = AvatarView::default();
    assert!(view.limbs().is_empty(), "nobody is there");
    settle(&mut view, &kora);
    assert_eq!(view.closet_problems(), [""; 0]);
    assert!(view.limbs().is_empty(), "in the closet");
    view.wear("Demon").unwrap();
    assert_eq!(view.limbs(), [Limb::Wings]);
    let play = |name: &str| {
        AvatarOrder::Motion(MotionOrder {
            play: Some(name.into()),
            ..MotionOrder::default()
        })
    };
    let done = told(&mut view, &kora, play("wings-fold"));
    assert_eq!(done.error, None);
    view.wear("Yoga").unwrap();
    assert!(view.limbs().is_empty());
    let done = told(&mut view, &kora, play("wings-fold"));
    assert!(done.error.unwrap().contains("no wings"));
}

#[test]
fn a_wrong_name_under_sway_is_told_and_the_outfit_still_works() {
    let (_dir, kora, closet) = home();
    let clothes = std::fs::read(closet.join("Yoga.glb")).unwrap();
    let card = json!({ "sway": { "sway_hat": { "stiffness": 0.5 } } });
    put(&closet, "Tie", &clothes, card);
    let mut view = AvatarView::default();
    settle(&mut view, &kora);
    assert_eq!(view.wear("Tie").as_deref(), Ok("Tie"));
    let problems = view.closet_problems();
    assert!(
        problems
            .iter()
            .any(|p| p.starts_with("Tie.json: 'sway_hat'")),
        "{problems:?}"
    );
}
