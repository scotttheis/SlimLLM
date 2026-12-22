use super::store_types::*;
use crate::api::Size;
use serde_json::{Value, json};

fn example() -> Value {
    json!({"format_version": 1, "revision": 7, "id": "20261210-184500-a1b2c3", "title": "A wooden shop sign",
     "created": "2026-12-10T18:45:00Z", "updated": "2026-12-10T18:46:10Z",
     "turns": [{
       "id": "t0002", "kind": "edit", "prompt": "Change the sign to read 'SLIM CAFE'",
       "created": "2026-12-10T18:45:50Z",
       "inputs": [{"from": "turn", "turn": "t0001"}, {"from": "attached", "file": "attached/t0002-1.jpg", "name": "logo.jpg"}],
       "size": {"width": 1024, "height": 1024},
       "status": "done", "error": null,
       "result": {"file": "pictures/t0002.png", "width": 1024, "height": 1024, "sha256": "abc"},
       "made_with": {"engine": "master-1221-9e2415c", "bundle": "qwen-image-2.1-omni-q4km-turbo8",
                     "seed": 1234567, "steps": 8, "strategy": "staged", "budget_mib": 6144, "seconds": 16.5}}]})
}

fn turn(id: &str, status: TurnStatus, seed: Option<u32>) -> Turn {
    Turn {
        id: id.into(),
        kind: TurnKind::Create,
        prompt: "p".into(),
        created: "2026-12-10T18:45:00Z".into(),
        inputs: vec![],
        size: Size {
            width: 512,
            height: 512,
        },
        status,
        error: None,
        result: (status == TurnStatus::Done).then(|| TurnResult {
            file: format!("pictures/{id}.png"),
            width: 512,
            height: 512,
            sha256: "x".into(),
        }),
        made_with: seed.map(|seed| MadeWith {
            engine: "e".into(),
            bundle: "b".into(),
            seed,
            steps: 8,
            strategy: crate::plan::Strategy::Resident,
            budget_mib: 0,
            seconds: 1.0,
        }),
        memory: Vec::new(),
        sent: None,
        copy: None,
    }
}

fn conv(turns: Vec<Turn>) -> Conversation {
    Conversation {
        removed_up_to: 0,
        format_version: FORMAT_VERSION,
        revision: 1,
        id: "i".into(),
        title: "t".into(),
        created: "c".into(),
        updated: "u".into(),
        turns,
    }
}

#[test]
fn store_types_example_round_trips() {
    let value = example();
    let c: Conversation = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(c.turns[0].inputs.len(), 2);
    assert_eq!(serde_json::to_value(&c).unwrap(), value);
}

#[test]
fn store_types_unknown_field_ignored() {
    let mut value = example();
    value["future"] = json!(1);
    value["turns"][0]["extra"] = json!({"a": 1});
    assert!(serde_json::from_value::<Conversation>(value).is_ok());
}

#[test]
fn store_types_newer_version_refused() {
    let mut c = conv(vec![]);
    assert!(check_version(&c).is_ok());
    c.format_version = 2;
    let err = check_version(&c).unwrap_err();
    assert_eq!(err.to_string(), "made by a newer SlimLLM");
}

#[test]
fn store_types_turn_ids_never_repeat() {
    let mut c = conv(vec![]);
    assert_eq!(next_turn_id(&c), "t0001");
    c.turns.push(turn("t0001", TurnStatus::Done, Some(1)));
    assert_eq!(next_turn_id(&c), "t0002");
    c.turns.push(turn("t0002", TurnStatus::Failed, None));
    assert_eq!(next_turn_id(&c), "t0003");
}

#[test]
fn store_types_title_cut_on_characters() {
    let long = "é".repeat(100);
    let t = title_from(&long);
    assert_eq!(t.chars().count(), 60);
    assert_eq!(title_from("  a\nb  "), "a b");
    assert_eq!(title_from("short"), "short");
}

#[test]
fn store_types_seeds_and_latest() {
    let c = conv(vec![
        turn("t0001", TurnStatus::Done, Some(5)),
        turn("t0002", TurnStatus::Failed, Some(6)),
        turn("t0003", TurnStatus::Stopped, None),
    ]);
    assert_eq!(c.used_seeds(), vec![5, 6]);
    assert_eq!(c.latest_result().unwrap().id, "t0001");
    assert!(conv(vec![]).latest_result().is_none());
}

#[test]
fn store_types_id_shape() {
    let id = new_conversation_id();
    assert_eq!(id.len(), 22);
    assert_eq!(id.as_bytes()[8], b'-');
}

#[test]
fn an_improve_turn_is_written_as_improve() {
    let text = serde_json::to_string(&TurnKind::Improve).unwrap();
    assert_eq!(text, "\"improve\"");
    let back: TurnKind = serde_json::from_str(&text).unwrap();
    assert_eq!(back, TurnKind::Improve);
}
