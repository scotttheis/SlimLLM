use crate::{
    api::{Phase, Progress},
    progress::ProgressMap,
    wire::JobAnswer,
};

fn replay(name: &str) -> Vec<Progress> {
    let mut map = ProgressMap::new();
    crate::wire_tests_support::fixture_lines(name)
        .into_iter()
        .filter_map(|l| {
            let a: JobAnswer = serde_json::from_value(l).expect("parse");
            map.update(&a)
        })
        .collect()
}

fn answer(json: &str) -> JobAnswer {
    serde_json::from_str(json).expect("parse")
}

#[test]
fn recorded_runs_climb_to_100() {
    for name in ["gen_ok.jsonl", "edit_ok.jsonl"] {
        let seen = replay(name);
        assert!(matches!(seen[0].phase, Phase::Starting | Phase::Reading));
        assert!(seen.windows(2).all(|w| w[0].percent <= w[1].percent));
        assert!(
            seen.iter()
                .any(|p| matches!(p.phase, Phase::Drawing { total: 8, .. }))
        );
        let last = seen.last().expect("last");
        assert_eq!(last.percent, 100);
        assert_eq!(last.phase, Phase::Finishing);
    }
}

#[test]
fn loading_numbers_are_not_steps() {
    let mut m = ProgressMap::new();
    let p = m
        .update(&answer(
            r#"{"status":"generating","progress":{"stage":"loading","completed":3,"total":9,"unit":"tensors"}}"#,
        ))
        .expect("p");
    assert_eq!(p.phase, Phase::Reading);
    assert_eq!(p.percent, 10);
}

#[test]
fn sampling_percent_and_no_going_back() {
    let mut m = ProgressMap::new();
    let p = m
        .update(&answer(
            r#"{"status":"generating","progress":{"stage":"sampling","completed":4,"total":8}}"#,
        ))
        .expect("p");
    assert_eq!(p.phase, Phase::Drawing { step: 4, total: 8 });
    assert_eq!(p.percent, 55);
    let back =
        answer(r#"{"status":"generating","progress":{"stage":"loading","completed":1,"total":1}}"#);
    assert!(m.update(&back).is_none());
    let tile =
        answer(r#"{"status":"generating","progress":{"stage":"tiling","completed":1,"total":4}}"#);
    let f = m.update(&tile).expect("finishing");
    assert_eq!((f.phase, f.percent), (Phase::Finishing, 95));
}

#[test]
fn tiling_before_sampling_is_reading() {
    let mut m = ProgressMap::new();
    let p = m
        .update(&answer(
            r#"{"status":"generating","progress":{"stage":"tiling","completed":1,"total":4}}"#,
        ))
        .expect("p");
    assert_eq!(p.phase, Phase::Reading);
}

#[test]
fn unknown_stage_changes_nothing() {
    let mut m = ProgressMap::new();
    let a = answer(r#"{"status":"generating","progress":{"stage":"zzz"}}"#);
    assert!(m.update(&a).is_none());
}
