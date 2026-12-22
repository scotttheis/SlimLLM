mod common;
use common::{fixture, fixture_lines};

fn json(name: &str) -> serde_json::Value {
    serde_json::from_str(&fixture(name)).unwrap()
}

#[test]
fn json_fixtures_parse() {
    for name in [
        "capabilities.json",
        "submitted.json",
        "cancelled.json",
        "failed_memory.json",
        "bad_request.json",
    ] {
        assert!(json(name).is_object(), "{name}");
    }
}

#[test]
fn job_answers_end_completed() {
    for name in ["gen_ok.jsonl", "edit_ok.jsonl"] {
        let lines = fixture_lines(name);
        assert!(!lines.is_empty());
        assert_eq!(lines.last().unwrap()["status"], "completed", "{name}");
    }
}

#[test]
fn failure_fixtures_say_why() {
    assert_eq!(json("cancelled.json")["status"], "cancelled");
    let failed = json("failed_memory.json");
    assert!(
        failed["error"]["message"]
            .as_str()
            .unwrap()
            .contains("weight preparation")
    );
}

#[test]
fn picture_fixtures_exist() {
    for name in ["alpha.png", "photo_rotated.jpg"] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        assert!(std::fs::metadata(path).unwrap().len() > 0, "{name}");
    }
}
